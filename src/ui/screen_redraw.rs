use crate::app::core::{CoreHandle, CoreState};
use crate::app::log::{LogBytes, log_get_level};
use crate::app::server::{marked_pane_state, server_is_marked};
pub use crate::app::server_client::Client;
use crate::app::server_client::server_client_draw_overlay;
use crate::config::options::number as option_number;
pub use crate::format::FormatTree;
use crate::mux::model::{ClientKey, PaneKey, WindowKey};
pub use crate::mux::session::Session;

pub use crate::mux::window::{LayoutCellKind, Pane, PaneBorderLines, Window};
use crate::mux::window::{
    window_pane_get_pane_lines, window_pane_get_pane_status, window_pane_is_floating, window_pane_is_visible,
    window_pane_mode, window_pane_scrollbar_overlay, window_pane_scrollbar_visible, windows_first, windows_next,
};
use crate::terminal::grid::{Cell, CellAttributes, grid_default_cell};
pub use crate::terminal::screen::Screen;
use crate::terminal::screen::ScreenMode;
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::screen_write::{screen_write_clear_dirty, screen_write_stop_sync};
use crate::terminal::style::{Style, style_add};
pub use crate::terminal::tty::{Tty, TtyStyleContext};
use crate::terminal::tty::{
    tty_cell, tty_check_overlay_range, tty_cursor, tty_default_colours, tty_puts, tty_reset, tty_sync_start,
    tty_update_mode, tty_window_offset,
};
use crate::terminal::tty_draw::tty_draw_line;
use crate::terminal::utf8::Utf8Char;
pub use crate::ui::menu::MenuState;
use crate::ui::menu::{menu_height, menu_screen, menu_update, menu_width, menu_x, menu_y};
pub use crate::ui::prompt::PromptDrawContext;
use crate::ui::prompt::prompt_draw;
use crate::ui::status::{status_line_size, status_message_redraw, status_redraw};
use crate::ui::window_border::{
    window_get_border_cell, window_get_fill_cell, window_make_pane_status, window_pane_get_border_cell,
    window_pane_get_border_style,
};
use crate::ui::window_copy::window_copy_get_current_offset;
use std::ptr;

pub struct RedrawScene {
    pub c: *mut Client,
    model: Option<CoreHandle>,
    window: Option<WindowKey>,
    lines: Vec<RedrawLine>,
    pub generation: u64,
    pub sx: u32,
    pub sy: u32,
    pub ox: u32,
    pub oy: u32,
}
#[derive(Default)]
pub struct RedrawLine {
    spans: [Vec<RedrawSpan>; REDRAW_SPAN_TYPES],
}
#[derive(Copy, Clone)]
pub struct RedrawSpan {
    pub x: u32,
    pub width: u32,
    pub data: RedrawSpanContent,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct RedrawSpanContent {
    pub r#type: RedrawSpanKind,
    pub details: RedrawSpanDetails,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union RedrawSpanDetails {
    pub pane: RedrawPaneCell,
    pub border: RedrawBorderCell,
    pub status: RedrawStatusCell,
    pub scrollbar: RedrawScrollbarCell,
    pub menu: RedrawMenuCell,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct RedrawMenuCell {
    pub md: *mut MenuState,
    pub px: u32,
    pub py: u32,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct RedrawScrollbarCell {
    pub pane: Option<PaneKey>,
    pub y: u32,
    pub height: u32,
    pub flags: i32,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct RedrawStatusCell {
    pub pane: Option<PaneKey>,
    pub offset: u32,
    pub cell_type: i32,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct RedrawBorderCell {
    pub top_pane: Option<PaneKey>,
    pub bottom_pane: Option<PaneKey>,
    pub left_pane: Option<PaneKey>,
    pub right_pane: Option<PaneKey>,
    pub style_pane: Option<PaneKey>,
    pub cell_type: i32,
    pub cell_mask: i32,
    pub top_lines: PaneBorderLines,
    pub bottom_lines: PaneBorderLines,
    pub left_lines: PaneBorderLines,
    pub right_lines: PaneBorderLines,
    pub flags: i32,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct RedrawPaneCell {
    pub pane: Option<PaneKey>,
    pub px: u32,
    pub py: u32,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct RedrawSpanKind(pub u32);
impl RedrawSpanKind {
    pub const REDRAW_SPAN_PANE: Self = Self(0);
    pub const REDRAW_SPAN_OUTSIDE: Self = Self(1);
    pub const REDRAW_SPAN_EMPTY: Self = Self(2);
    pub const REDRAW_SPAN_STATUS: Self = Self(3);
    pub const REDRAW_SPAN_BORDER: Self = Self(4);
    pub const REDRAW_SPAN_SCROLLBAR: Self = Self(5);
    pub const REDRAW_SPAN_MENU: Self = Self(6);
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct RedrawContext {
    pub scene: *mut RedrawScene,
    model: Option<CoreHandle>,
    active_pane: Option<PaneKey>,
    marked_pane: Option<PaneKey>,
    pub status_lines: u32,
    pub pane_lines: PaneBorderLines,
    pub default_gc: Cell,
    pub flags: i32,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct RedrawBuildCell {
    pub data: RedrawSpanContent,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct RedrawBuildContext {
    pub c: *mut Client,
    model: Option<CoreHandle>,
    window: Option<WindowKey>,
    pub ox: u32,
    pub oy: u32,
    pub sx: u32,
    pub sy: u32,
    pub ind: i32,
    pub cells: *mut RedrawBuildCell,
}

fn redraw_window(model: Option<CoreHandle>, key: Option<WindowKey>) -> *mut Window {
    let (Some(model), Some(key)) = (model, key) else {
        return ptr::null_mut();
    };
    // SAFETY: redraw state only lives on the server role while its driver owns the core;
    // this lookup does not re-enter the registry or retain the reference.
    unsafe {
        model.with_registry(|registry| {
            registry
                .window_storage(key)
                .map_or(ptr::null_mut(), |window| ptr::from_ref(window).cast_mut())
        })
    }
}

fn redraw_lookup_pane(model: Option<CoreHandle>, key: Option<PaneKey>) -> *mut Pane {
    let (Some(model), Some(key)) = (model, key) else {
        return ptr::null_mut();
    };
    // SAFETY: redraw state only lives on the server role while its driver owns the core;
    // this lookup does not re-enter the registry or retain the reference.
    unsafe {
        model.with_registry(|registry| {
            registry
                .pane(key)
                .map_or(ptr::null_mut(), |pane| ptr::from_ref(pane).cast_mut())
        })
    }
}

impl RedrawScene {
    fn window(&self) -> *mut Window {
        redraw_window(self.model, self.window)
    }

    fn pane(&self, key: Option<PaneKey>) -> *mut Pane {
        redraw_lookup_pane(self.model, key)
    }
}

impl RedrawBuildContext {
    fn window(&self) -> *mut Window {
        redraw_window(self.model, self.window)
    }
}

impl RedrawContext {
    fn pane(&self, key: Option<PaneKey>) -> *mut Pane {
        redraw_lookup_pane(self.model, key)
    }

    fn active_pane(&self) -> *mut Pane {
        self.pane(self.active_pane)
    }

    fn marked_pane(&self) -> *mut Pane {
        self.pane(self.marked_pane)
    }
}
pub const CELL_UD: i32 = 1;
pub const CELL_LR: i32 = 2;
pub const CELL_RD: i32 = 3;
pub const CELL_LD: i32 = 4;
pub const CELL_RU: i32 = 5;
pub const CELL_LU: i32 = 6;
pub const CELL_LRD: i32 = 7;
pub const CELL_LRU: i32 = 8;
pub const CELL_URD: i32 = 9;
pub const CELL_ULD: i32 = 10;
pub const CELL_LRUD: i32 = 11;
pub const CELL_NONE: i32 = 12;
pub const PANE_BORDER_COLOUR: i32 = 1;
pub const PANE_BORDER_ARROWS: i32 = 2;
pub const PANE_BORDER_BOTH: i32 = 3;
pub const WINDOW_PANE_NO_MODE: i32 = 0;
pub const PANE_STATUS_OFF: i32 = 0;
pub const PANE_STATUS_TOP: i32 = 1;
pub const PANE_STATUS_BOTTOM: i32 = 2;
pub const PANE_SCROLLBARS_LEFT: i32 = 1;

pub const REDRAW_SPAN_TYPES: usize = 7;
pub const REDRAW_BORDER_L: i32 = 1;
pub const REDRAW_BORDER_R: i32 = 2;
pub const REDRAW_BORDER_U: i32 = 4;
pub const REDRAW_BORDER_D: i32 = 8;
pub const REDRAW_BORDER_IS_ARROW: i32 = 1;
pub const REDRAW_SCROLLBAR_LEFT: i32 = 2;
pub const REDRAW_SCROLLBAR_RIGHT: i32 = 4;
pub const REDRAW_SCROLLBAR_OVERLAY: i32 = 8;
pub const REDRAW_PANE: i32 = 1;
pub const REDRAW_OUTSIDE: i32 = 2;
pub const REDRAW_EMPTY: i32 = 4;
pub const REDRAW_PANE_BORDER: i32 = 8;
pub const REDRAW_PANE_STATUS: i32 = 0x10;
pub const REDRAW_PANE_SCROLLBAR: i32 = 0x20;
pub const REDRAW_STATUS: i32 = 0x40;
pub const REDRAW_MENU: i32 = 0x80;
pub const REDRAW_OVERLAY: i32 = 0x100;
pub const REDRAW_ALL: i32 = 0x7fffffff;
pub const REDRAW_START_ISOLATE: [::core::ffi::c_char; 4] = [0xe2_u8 as i8, 0x81_u8 as i8, 0xa6_u8 as i8, 0];
pub const REDRAW_END_ISOLATE: [::core::ffi::c_char; 4] = [0xe2_u8 as i8, 0x81_u8 as i8, 0xa9_u8 as i8, 0];
pub const REDRAW_ISOLATES: i32 = 1;
pub const REDRAW_DEFAULT_SET: i32 = 2;
pub const REDRAW_STATUS_TOP: i32 = 4;
fn redraw_flags_to_string(flags: i32) -> Vec<u8> {
    let mut labels: Vec<&[u8]> = Vec::new();
    if flags & REDRAW_STATUS != 0 {
        labels.push(b"status");
    }
    if flags & REDRAW_PANE != 0 {
        labels.push(b"pane");
    }
    if flags & REDRAW_PANE_BORDER != 0 {
        labels.push(b"border");
    }
    if flags & REDRAW_PANE_STATUS != 0 {
        labels.push(b"pane-status");
    }
    if flags & REDRAW_PANE_SCROLLBAR != 0 {
        labels.push(b"scrollbar");
    }
    if flags & REDRAW_MENU != 0 {
        labels.push(b"menu");
    }
    if flags & REDRAW_OVERLAY != 0 {
        labels.push(b"overlay");
    }
    if flags == REDRAW_ALL {
        labels.push(b"all");
    }
    let mut message = Vec::new();
    for (index, label) in labels
        .iter()
        .enumerate()
    {
        if index != 0 {
            message.push(b' ');
        }
        message.extend_from_slice(label);
    }
    message
}
unsafe fn redraw_get_window_offset(
    mut c: *mut Client,
    mut ox: *mut u32,
    mut oy: *mut u32,
    mut sx: *mut u32,
    mut sy: *mut u32,
) {
    let mut tty_sx: u32 = 0;
    let mut tty_sy: u32 = 0;
    tty_window_offset(&raw mut (*c).tty, ox, oy, sx, sy);
    tty_sx = (*c)
        .tty
        .width;
    // A terminal size reply may be shorter than the configured status area.
    tty_sy = (*c)
        .tty
        .height
        .wrapping_sub(status_line_size(c));
    if *sx < tty_sx {
        *sx = tty_sx;
    }
    if *sy < tty_sy {
        *sy = tty_sy;
    }
}
unsafe fn redraw_set_context(c: *mut Client, context: &mut RedrawBuildContext) {
    let client = &*c;
    let session = &*client.session();
    let winlink = &*session.current();
    let window = &*winlink.window();
    ptr::write_bytes(context, 0, 1);
    context.c = c;
    context.model = window.model;
    context.window = window.key;
    redraw_get_window_offset(
        c,
        &raw mut context.ox,
        &raw mut context.oy,
        &raw mut context.sx,
        &raw mut context.sy,
    );
    let core = window.model();
    context.ind = option_number(core.state(), window.option_owner(), b"pane-border-indicators") as i32;
}
unsafe fn redraw_get_build_cell(
    mut bctx: *mut RedrawBuildContext,
    mut x: u32,
    mut y: u32,
) -> *mut RedrawBuildCell {
    return (*bctx)
        .cells
        .offset((y as usize * (*bctx).sx as usize + x as usize) as isize);
}
unsafe fn redraw_reset_cell(mut bctx: *mut RedrawBuildContext, mut x: u32, mut y: u32) {
    let mut bc: *mut RedrawBuildCell = redraw_get_build_cell(bctx, x, y);
    let mut w: *mut Window = (*bctx).window();
    ptr::write_bytes(bc, 0, 1);
    if (*bctx).ox + x < (*w).sx && (*bctx).oy + y < (*w).sy {
        (*bc)
            .data
            .r#type = RedrawSpanKind::REDRAW_SPAN_EMPTY;
    } else {
        (*bc)
            .data
            .r#type = RedrawSpanKind::REDRAW_SPAN_OUTSIDE;
    };
}
fn redraw_visible_axis(window_position: i32, window_size: u32, view_offset: u32, view_size: u32) -> Option<u32> {
    if window_position < 0 {
        return None;
    }
    let position = window_position as u32;
    if position > window_size || position < view_offset {
        return None;
    }
    let visible_position = position - view_offset;
    (visible_position < view_size).then_some(visible_position)
}

unsafe fn redraw_window_to_scene(
    mut bctx: *mut RedrawBuildContext,
    mut wx: i32,
    mut wy: i32,
    mut x: *mut u32,
    mut y: *mut u32,
) -> i32 {
    let context = &*bctx;
    let window = &*context.window();
    let Some(scene_x) = redraw_visible_axis(wx, window.sx, context.ox, context.sx) else {
        return 0;
    };
    let Some(scene_y) = redraw_visible_axis(wy, window.sy, context.oy, context.sy) else {
        return 0;
    };
    *x = scene_x;
    *y = scene_y;
    1
}
unsafe fn redraw_pane_to_scene(
    mut bctx: *mut RedrawBuildContext,
    mut wp: *mut Pane,
    mut px: i32,
    mut py: i32,
    mut x: *mut u32,
    mut y: *mut u32,
) -> i32 {
    let mut wx: i32 = (*wp).xoff + px;
    let mut wy: i32 = (*wp).yoff + py;
    let mut left: i32 = 0;
    let mut right: i32 = 0;
    let mut top: i32 = 0;
    let mut bottom: i32 = 0;
    let context = &*bctx;
    let window = &*context.window();
    if window_pane_is_floating(wp) != 0 {
        left = (*wp).xoff - 1;
        right = (*wp).xoff + (*wp).sx as i32;
        top = (*wp).yoff - 1;
        bottom = (*wp).yoff + (*wp).sy as i32;
        if left < 0 && wx < 0 {
            return 0;
        }
        if right > window.sx as i32 && wx >= window.sx as i32 {
            return 0;
        }
        if top < 0 && wy < 0 {
            return 0;
        }
        if bottom > window.sy as i32 && wy >= window.sy as i32 {
            return 0;
        }
    }
    return redraw_window_to_scene(bctx, wx, wy, x, y);
}
fn redraw_get_cell_type(mut mask: i32) -> i32 {
    match mask {
        15 => return CELL_LRUD,
        7 => return CELL_LRU,
        11 => return CELL_LRD,
        3 | REDRAW_BORDER_L | REDRAW_BORDER_R => return CELL_LR,
        13 => return CELL_ULD,
        5 => return CELL_LU,
        9 => return CELL_LD,
        14 => return CELL_URD,
        6 => return CELL_RU,
        10 => return CELL_RD,
        12 | REDRAW_BORDER_U | REDRAW_BORDER_D => return CELL_UD,
        _ => {}
    }
    return CELL_NONE;
}
unsafe fn redraw_check_two_pane_colours(mut w: *mut Window, mut r#type: *mut LayoutCellKind) -> i32 {
    let mut wp: *mut Pane = ptr::null_mut();
    let mut count: u32 = 0;
    wp = crate::mux::window::window_pane_first(w);
    while !wp.is_null() {
        let pane = &*wp;
        let cell = pane.layout_cell();
        if window_pane_is_floating(wp) == 0 && cell.is_some() {
            count += 1;
            let window = &*w;
            let parent = window
                .layout
                .parent(cell.expect("pane layout cell"));
            if count > 2 || parent.is_none() {
                return 0;
            }
            *r#type = window
                .layout
                .kind(parent.expect("layout parent"));
        }
        wp = crate::mux::window::window_pane_next(w, wp);
    }
    return (count == 2) as i32;
}
unsafe fn redraw_mark_pane_inside(mut bctx: *mut RedrawBuildContext, mut wp: *mut Pane) {
    let pane_key = Some((&*wp).model_key());
    let mut bc: *mut RedrawBuildCell = ptr::null_mut();
    let mut px: u32 = 0;
    let mut py: u32 = 0;
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    py = 0;
    while py < (*wp).sy {
        px = 0;
        while px < (*wp).sx {
            if redraw_pane_to_scene(bctx, wp, px as i32, py as i32, &raw mut x, &raw mut y) != 0 {
                bc = redraw_get_build_cell(bctx, x, y);
                ptr::write_bytes(bc, 0, 1);
                (*bc)
                    .data
                    .r#type = RedrawSpanKind::REDRAW_SPAN_PANE;
                (*bc)
                    .data
                    .details
                    .pane
                    .pane = pane_key;
                (*bc)
                    .data
                    .details
                    .pane
                    .px = px;
                (*bc)
                    .data
                    .details
                    .pane
                    .py = py;
            }
            px += 1;
        }
        py += 1;
    }
}
unsafe fn redraw_mark_pane_scrollbar(
    mut bctx: *mut RedrawBuildContext,
    mut wp: *mut Pane,
    mut sb_w: i32,
    mut sb_left: i32,
    mut overlay: i32,
) {
    let pane_key = Some((&*wp).model_key());
    let mut bc: *mut RedrawBuildCell = ptr::null_mut();
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let mut wx: i32 = 0;
    let mut wy: i32 = 0;
    let mut sx: i32 = 0;
    let mut ex: i32 = 0;
    let mut sy: u32 = 0;
    if sb_w == 0 {
        return;
    }
    if overlay != 0 && sb_left != 0 {
        sx = (*wp).xoff;
        ex = sx + sb_w - 1;
    } else if overlay != 0 {
        ex = (*wp).xoff + (*wp).sx as i32 - 1;
        sx = ex - sb_w + 1;
    } else if sb_left != 0 {
        sx = (*wp).xoff - sb_w;
        ex = (*wp).xoff - 1;
    } else {
        sx = (*wp).xoff + (*wp).sx as i32;
        ex = sx + sb_w - 1;
    }
    sy = 0;
    while sy < (*wp).sy {
        wy = (*wp).yoff + sy as i32;
        wx = sx;
        while wx <= ex {
            if redraw_window_to_scene(bctx, wx, wy, &raw mut x, &raw mut y) != 0 {
                bc = redraw_get_build_cell(bctx, x, y);
                ptr::write_bytes(bc, 0, 1);
                (*bc)
                    .data
                    .r#type = RedrawSpanKind::REDRAW_SPAN_SCROLLBAR;
                (*bc)
                    .data
                    .details
                    .scrollbar
                    .pane = pane_key;
                (*bc)
                    .data
                    .details
                    .scrollbar
                    .y = sy;
                (*bc)
                    .data
                    .details
                    .scrollbar
                    .height = (*wp).sy;
                if sb_left != 0 {
                    (*bc)
                        .data
                        .details
                        .scrollbar
                        .flags |= REDRAW_SCROLLBAR_LEFT;
                } else {
                    (*bc)
                        .data
                        .details
                        .scrollbar
                        .flags |= REDRAW_SCROLLBAR_RIGHT;
                }
                if overlay != 0 {
                    (*bc)
                        .data
                        .details
                        .scrollbar
                        .flags |= REDRAW_SCROLLBAR_OVERLAY;
                }
            }
            wx += 1;
        }
        sy += 1;
    }
}
unsafe fn redraw_data_has_pane(data: &RedrawSpanContent, pane: &Pane) -> bool {
    let pane_key = Some(pane.model_key());
    let border = data
        .details
        .border;
    border.top_pane == pane_key
        || border.bottom_pane == pane_key
        || border.left_pane == pane_key
        || border.right_pane == pane_key
}
unsafe fn redraw_mark_border_cell(
    mut bctx: *mut RedrawBuildContext,
    mut wx: i32,
    mut wy: i32,
    mut wp: *mut Pane,
    mut top_owner: i32,
    mut bottom_owner: i32,
    mut mask: i32,
    mut pane_lines_0: PaneBorderLines,
    mut floating: i32,
) {
    let pane_key = Some((&*wp).model_key());
    let mut bc: *mut RedrawBuildCell = ptr::null_mut();
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let mut reset: i32 = 0;
    if redraw_window_to_scene(bctx, wx, wy, &raw mut x, &raw mut y) == 0 {
        return;
    }
    bc = redraw_get_build_cell(bctx, x, y);
    if floating == 0 {
        if (*bc)
            .data
            .r#type
            .0
            == RedrawSpanKind::REDRAW_SPAN_EMPTY.0
            || (*bc)
                .data
                .r#type
                .0
                == RedrawSpanKind::REDRAW_SPAN_OUTSIDE.0
        {
            reset = 1;
        } else if (*bc)
            .data
            .r#type
            .0
            != RedrawSpanKind::REDRAW_SPAN_BORDER.0
        {
            return;
        }
    } else if (*bc)
        .data
        .r#type
        .0
        != RedrawSpanKind::REDRAW_SPAN_BORDER.0
        || !redraw_data_has_pane(&(*bc).data, &*wp)
    {
        reset = 1;
    }
    if reset != 0 {
        ptr::write_bytes(bc, 0, 1);
        (*bc)
            .data
            .r#type = RedrawSpanKind::REDRAW_SPAN_BORDER;
    }
    if top_owner != 0 {
        (*bc)
            .data
            .details
            .border
            .top_pane = pane_key;
        (*bc)
            .data
            .details
            .border
            .top_lines = pane_lines_0;
    }
    if bottom_owner != 0 {
        (*bc)
            .data
            .details
            .border
            .bottom_pane = pane_key;
        (*bc)
            .data
            .details
            .border
            .bottom_lines = pane_lines_0;
    }
    if mask & (REDRAW_BORDER_U | REDRAW_BORDER_D) != 0 {
        if wx < (*wp).xoff {
            (*bc)
                .data
                .details
                .border
                .right_pane = pane_key;
            (*bc)
                .data
                .details
                .border
                .right_lines = pane_lines_0;
        } else if wx >= (*wp).xoff + (*wp).sx as i32 {
            (*bc)
                .data
                .details
                .border
                .left_pane = pane_key;
            (*bc)
                .data
                .details
                .border
                .left_lines = pane_lines_0;
        }
    }
    mask |= (*bc)
        .data
        .details
        .border
        .cell_mask;
    (*bc)
        .data
        .details
        .border
        .cell_mask = mask;
    (*bc)
        .data
        .details
        .border
        .cell_type = redraw_get_cell_type(mask);
}
unsafe fn redraw_mark_border_status(
    mut bctx: *mut RedrawBuildContext,
    mut wp: *mut Pane,
    _left: i32,
    mut right: i32,
    mut top: i32,
    mut bottom: i32,
) {
    let pane_key = Some((&*wp).model_key());
    let mut bc: *mut RedrawBuildCell = ptr::null_mut();
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let mut off: u32 = 0;
    let mut pane_status: i32 = 0;
    let mut wy: i32 = 0;
    let mut sx: i32 = 0;
    let mut ex: i32 = 0;
    let mut wx: i32 = 0;
    let mut cell_type: i32 = 0;
    pane_status = window_pane_get_pane_status(wp);
    if pane_status == PANE_STATUS_OFF {
        return;
    }
    if pane_status == PANE_STATUS_TOP {
        wy = top;
    } else {
        wy = bottom;
    }
    sx = (*wp).xoff + 2;
    ex = right - 1;
    if sx > ex {
        return;
    }
    wx = sx;
    while wx <= ex {
        if redraw_window_to_scene(bctx, wx, wy, &raw mut x, &raw mut y) != 0 {
            bc = redraw_get_build_cell(bctx, x, y);
            if (*bc)
                .data
                .r#type
                .0
                == RedrawSpanKind::REDRAW_SPAN_BORDER.0
            {
                cell_type = (*bc)
                    .data
                    .details
                    .border
                    .cell_type;
                (*bc)
                    .data
                    .r#type = RedrawSpanKind::REDRAW_SPAN_STATUS;
                (*bc)
                    .data
                    .details
                    .status
                    .pane = pane_key;
                (*bc)
                    .data
                    .details
                    .status
                    .offset = off;
                (*bc)
                    .data
                    .details
                    .status
                    .cell_type = cell_type;
            }
        }
        wx += 1;
        off += 1;
    }
}
unsafe fn redraw_mark_border_arrows(
    mut bctx: *mut RedrawBuildContext,
    mut wp: *mut Pane,
    mut left: i32,
    mut right: i32,
    mut top: i32,
    mut bottom: i32,
) {
    let mut bc: *mut RedrawBuildCell = ptr::null_mut();
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let mut wx: i32 = 0;
    let mut wy: i32 = 0;
    if (*bctx).ind != PANE_BORDER_ARROWS && (*bctx).ind != PANE_BORDER_BOTH {
        return;
    }
    wx = (*wp).xoff + 1;
    if wx >= left && wx <= right {
        wy = top;
        if redraw_window_to_scene(bctx, wx, wy, &raw mut x, &raw mut y) != 0 {
            bc = redraw_get_build_cell(bctx, x, y);
            if (*bc)
                .data
                .r#type
                .0
                == RedrawSpanKind::REDRAW_SPAN_BORDER.0
            {
                (*bc)
                    .data
                    .details
                    .border
                    .flags |= REDRAW_BORDER_IS_ARROW;
            }
        }
        wy = bottom;
        if redraw_window_to_scene(bctx, wx, wy, &raw mut x, &raw mut y) != 0 {
            bc = redraw_get_build_cell(bctx, x, y);
            if (*bc)
                .data
                .r#type
                .0
                == RedrawSpanKind::REDRAW_SPAN_BORDER.0
            {
                (*bc)
                    .data
                    .details
                    .border
                    .flags |= REDRAW_BORDER_IS_ARROW;
            }
        }
    }
    wy = (*wp).yoff + 1;
    if wy >= top && wy <= bottom {
        wx = left;
        if redraw_window_to_scene(bctx, wx, wy, &raw mut x, &raw mut y) != 0 {
            bc = redraw_get_build_cell(bctx, x, y);
            if (*bc)
                .data
                .r#type
                .0
                == RedrawSpanKind::REDRAW_SPAN_BORDER.0
            {
                (*bc)
                    .data
                    .details
                    .border
                    .flags |= REDRAW_BORDER_IS_ARROW;
            }
        }
        wx = right;
        if redraw_window_to_scene(bctx, wx, wy, &raw mut x, &raw mut y) != 0 {
            bc = redraw_get_build_cell(bctx, x, y);
            if (*bc)
                .data
                .r#type
                .0
                == RedrawSpanKind::REDRAW_SPAN_BORDER.0
            {
                (*bc)
                    .data
                    .details
                    .border
                    .flags |= REDRAW_BORDER_IS_ARROW;
            }
        }
    }
}
unsafe fn redraw_mark_pane_borders(
    mut bctx: *mut RedrawBuildContext,
    mut wp: *mut Pane,
    mut sb_w: i32,
    mut sb_left: i32,
) {
    let mut pane_lines_0: PaneBorderLines = window_pane_get_pane_lines(wp);
    let mut pane_status: i32 = 0;
    let mut left: i32 = 0;
    let mut right: i32 = 0;
    let mut top: i32 = 0;
    let mut bottom: i32 = 0;
    let mut wx: i32 = 0;
    let mut wy: i32 = 0;
    let mut mark_top: i32 = 0;
    let mut mark_bottom: i32 = 0;
    let mut mark_left: i32 = 0;
    let mut mark_right: i32 = 0;
    let mut mask: i32 = 0;
    let mut floating: i32 = window_pane_is_floating(wp);
    let context = &*bctx;
    let window = &*context.window();
    if floating != 0 && pane_lines_0.0 == PaneBorderLines::PANE_LINES_NONE.0 {
        return;
    }
    pane_status = window_pane_get_pane_status(wp);
    left = (*wp).xoff - 1;
    right = (*wp).xoff + (*wp).sx as i32;
    if sb_w != 0 {
        if sb_left != 0 {
            left -= sb_w;
        } else {
            right += sb_w;
        }
    }
    top = (*wp).yoff - 1;
    bottom = (*wp).yoff + (*wp).sy as i32;
    mark_left = (left >= 0) as i32;
    mark_top = (top >= 0) as i32;
    if floating != 0 {
        mark_right = (right < window.sx as i32) as i32;
        mark_bottom = (bottom < window.sy as i32) as i32;
        if left < 0 {
            left = 0;
        }
        if right >= window.sx as i32 {
            right = window.sx as i32 - 1;
        }
        if top < 0 {
            top = 0;
        }
        if bottom >= window.sy as i32 {
            bottom = window.sy as i32 - 1;
        }
    } else {
        mark_right = (right <= window.sx as i32) as i32;
        mark_bottom = (bottom <= window.sy as i32) as i32;
        if pane_status == PANE_STATUS_TOP && bottom < window.sy as i32 {
            mark_bottom = 0;
        } else if pane_status == PANE_STATUS_BOTTOM {
            mark_top = 0;
        }
    }
    if mark_top != 0 {
        wx = left;
        while wx <= right {
            mask = 0;
            if wx > left {
                mask |= REDRAW_BORDER_L;
            }
            if wx < right {
                mask |= REDRAW_BORDER_R;
            }
            redraw_mark_border_cell(bctx, wx, top, wp, 0, 1, mask, pane_lines_0, floating);
            wx += 1;
        }
    }
    if mark_bottom != 0 {
        wx = left;
        while wx <= right {
            mask = 0;
            if wx > left {
                mask |= REDRAW_BORDER_L;
            }
            if wx < right {
                mask |= REDRAW_BORDER_R;
            }
            redraw_mark_border_cell(bctx, wx, bottom, wp, 1, 0, mask, pane_lines_0, floating);
            wx += 1;
        }
    }
    if mark_left != 0 {
        wy = top;
        while wy <= bottom {
            mask = 0;
            if wy > top {
                mask |= REDRAW_BORDER_U;
            }
            if wy < bottom {
                mask |= REDRAW_BORDER_D;
            }
            redraw_mark_border_cell(bctx, left, wy, wp, 0, 0, mask, pane_lines_0, floating);
            wy += 1;
        }
    }
    if mark_right != 0 {
        wy = top;
        while wy <= bottom {
            mask = 0;
            if wy > top {
                mask |= REDRAW_BORDER_U;
            }
            if wy < bottom {
                mask |= REDRAW_BORDER_D;
            }
            redraw_mark_border_cell(bctx, right, wy, wp, 0, 0, mask, pane_lines_0, floating);
            wy += 1;
        }
    }
    redraw_mark_border_status(bctx, wp, left, right, top, bottom);
    redraw_mark_border_arrows(bctx, wp, left, right, top, bottom);
}
unsafe fn redraw_mark_pane(mut bctx: *mut RedrawBuildContext, mut wp: *mut Pane) {
    let mut sb_w: i32 = 0;
    let mut sb_left: i32 = 0;
    let mut overlay: i32 = 0;
    if window_pane_is_visible(wp) == 0 {
        return;
    }
    if window_pane_scrollbar_visible(wp) != 0 {
        overlay = window_pane_scrollbar_overlay(wp);
        if overlay != 0 {
            sb_w = (*wp)
                .scrollbar_style
                .scrollbar_width()
                + (*wp)
                    .scrollbar_style
                    .scrollbar_pad();
            if sb_w > (*wp).sx as i32 {
                sb_w = (*wp)
                    .scrollbar_style
                    .scrollbar_width();
                if sb_w > (*wp).sx as i32 {
                    sb_w = (*wp).sx as i32;
                }
            }
        } else {
            sb_w = (*wp)
                .scrollbar_style
                .scrollbar_width()
                + (*wp)
                    .scrollbar_style
                    .scrollbar_pad();
        }
    }
    let context = &*bctx;
    let window = &*context.window();
    if sb_w != 0 && window.sb_pos == PANE_SCROLLBARS_LEFT {
        sb_left = 1;
    }
    redraw_mark_pane_inside(bctx, wp);
    redraw_mark_pane_borders(bctx, wp, if overlay != 0 { 0 } else { sb_w }, sb_left);
    redraw_mark_pane_scrollbar(bctx, wp, sb_w, sb_left, overlay);
}
unsafe fn redraw_mark_two_pane_colours(mut bctx: *mut RedrawBuildContext) {
    let mut bc: *mut RedrawBuildCell = ptr::null_mut();
    let mut sd: *mut RedrawSpanContent = ptr::null_mut();
    let mut r#type: LayoutCellKind = LayoutCellKind::LAYOUT_LEFTRIGHT;
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let mut wx: u32 = 0;
    let mut wy: u32 = 0;
    if (*bctx).ind != PANE_BORDER_COLOUR && (*bctx).ind != PANE_BORDER_BOTH {
        return;
    }
    if redraw_check_two_pane_colours((*bctx).window(), &raw mut r#type) == 0 {
        return;
    }
    let context = &*bctx;
    let window = &*context.window();
    y = 0;
    while y < (*bctx).sy {
        x = 0;
        while x < (*bctx).sx {
            bc = redraw_get_build_cell(bctx, x, y);
            if (*bc)
                .data
                .r#type
                .0
                == RedrawSpanKind::REDRAW_SPAN_BORDER.0
            {
                sd = &raw mut (*bc).data;
                wx = (*bctx).ox + x;
                wy = (*bctx).oy + y;
                if r#type.0 == LayoutCellKind::LAYOUT_LEFTRIGHT.0
                    && (*sd)
                        .details
                        .border
                        .left_pane
                        .is_some()
                    && (*sd)
                        .details
                        .border
                        .right_pane
                        .is_some()
                {
                    if wy <= window.sy / 2 {
                        (*sd)
                            .details
                            .border
                            .style_pane = (*sd)
                            .details
                            .border
                            .left_pane;
                    } else {
                        (*sd)
                            .details
                            .border
                            .style_pane = (*sd)
                            .details
                            .border
                            .right_pane;
                    }
                } else if r#type.0 == LayoutCellKind::LAYOUT_TOPBOTTOM.0
                    && (*sd)
                        .details
                        .border
                        .top_pane
                        .is_some()
                    && (*sd)
                        .details
                        .border
                        .bottom_pane
                        .is_some()
                {
                    if wx <= window.sx / 2 {
                        (*sd)
                            .details
                            .border
                            .style_pane = (*sd)
                            .details
                            .border
                            .top_pane;
                    } else {
                        (*sd)
                            .details
                            .border
                            .style_pane = (*sd)
                            .details
                            .border
                            .bottom_pane;
                    }
                }
            }
            x += 1;
        }
        y += 1;
    }
}
unsafe fn redraw_mark_menu(mut bctx: *mut RedrawBuildContext) {
    let context = &*bctx;
    let window = &*context.window();
    let Some(menu) = window
        .menu
        .as_deref()
    else {
        return;
    };
    let md = ptr::from_ref(menu).cast_mut();
    let mut bc: *mut RedrawBuildCell = ptr::null_mut();
    let mut px: u32 = 0;
    let mut py: u32 = 0;
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    sx = menu_width(md);
    sy = menu_height(md);
    py = 0;
    while py < sy {
        px = 0;
        while px < sx {
            if redraw_window_to_scene(
                bctx,
                (menu_x(md) + px) as i32,
                (menu_y(md) + py) as i32,
                &raw mut x,
                &raw mut y,
            ) != 0
            {
                bc = redraw_get_build_cell(bctx, x, y);
                ptr::write_bytes(bc, 0, 1);
                (*bc)
                    .data
                    .r#type = RedrawSpanKind::REDRAW_SPAN_MENU;
                (*bc)
                    .data
                    .details
                    .menu
                    .md = md;
                (*bc)
                    .data
                    .details
                    .menu
                    .px = px;
                (*bc)
                    .data
                    .details
                    .menu
                    .py = py;
            }
            px += 1;
        }
        py += 1;
    }
}
unsafe fn redraw_compare_data(a: &RedrawBuildCell, b: &RedrawBuildCell) -> i32 {
    if a.data
        .r#type
        .0
        != b.data
            .r#type
            .0
    {
        return 0;
    }
    match a
        .data
        .r#type
    {
        RedrawSpanKind::REDRAW_SPAN_PANE => {
            let left = a
                .data
                .details
                .pane;
            let right = b
                .data
                .details
                .pane;
            if left.pane != right.pane || left.py != right.py || left.px + 1 != right.px {
                return 0;
            }
            1
        }
        RedrawSpanKind::REDRAW_SPAN_BORDER => {
            let left = a
                .data
                .details
                .border;
            let right = b
                .data
                .details
                .border;
            if left.top_pane != right.top_pane
                || left.bottom_pane != right.bottom_pane
                || left.left_pane != right.left_pane
                || left.right_pane != right.right_pane
                || left.style_pane != right.style_pane
                || left
                    .top_lines
                    .0
                    != right
                        .top_lines
                        .0
                || left
                    .bottom_lines
                    .0
                    != right
                        .bottom_lines
                        .0
                || left
                    .left_lines
                    .0
                    != right
                        .left_lines
                        .0
                || left
                    .right_lines
                    .0
                    != right
                        .right_lines
                        .0
                || left.cell_type != right.cell_type
                || left.cell_mask != right.cell_mask
                || left.flags != right.flags
                || left.flags & REDRAW_BORDER_IS_ARROW != 0
            {
                return 0;
            }
            1
        }
        RedrawSpanKind::REDRAW_SPAN_STATUS => {
            let left = a
                .data
                .details
                .status;
            let right = b
                .data
                .details
                .status;
            if left.pane != right.pane || left.offset + 1 != right.offset || left.cell_type != right.cell_type {
                return 0;
            }
            1
        }
        RedrawSpanKind::REDRAW_SPAN_SCROLLBAR => {
            let left = a
                .data
                .details
                .scrollbar;
            let right = b
                .data
                .details
                .scrollbar;
            if left.pane != right.pane
                || left.y != right.y
                || left.height != right.height
                || left.flags != right.flags
            {
                return 0;
            }
            1
        }
        RedrawSpanKind::REDRAW_SPAN_MENU => {
            let left = a
                .data
                .details
                .menu;
            let right = b
                .data
                .details
                .menu;
            if !ptr::addr_eq(left.md, right.md) || left.py != right.py || left.px + 1 != right.px {
                return 0;
            }
            1
        }
        RedrawSpanKind::REDRAW_SPAN_OUTSIDE | RedrawSpanKind::REDRAW_SPAN_EMPTY => 1,
        _ => 0,
    }
}
unsafe fn redraw_build_cells(bctx: *mut RedrawBuildContext) -> Vec<RedrawBuildCell> {
    let mut w: *mut Window = (*bctx).window();
    let mut wp: *mut Pane = ptr::null_mut();
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let Some(cell_count) = ((*bctx).sx as usize).checked_mul((*bctx).sy as usize) else {
        crate::fatalx!("redraw_build_cells: too many cells");
    };
    let mut cells = vec![std::mem::zeroed::<RedrawBuildCell>(); cell_count];
    (*bctx).cells = cells.as_mut_ptr();
    y = 0;
    while y < (*bctx).sy {
        x = 0;
        while x < (*bctx).sx {
            redraw_reset_cell(bctx, x, y);
            x += 1;
        }
        y += 1;
    }
    wp = crate::mux::window::window_pane_zlast(w);
    while !wp.is_null() {
        redraw_mark_pane(bctx, wp);
        wp = crate::mux::window::window_pane_zprevious(w, wp);
    }
    redraw_mark_two_pane_colours(bctx);
    redraw_mark_menu(bctx);
    cells
}
unsafe fn redraw_make_scene(mut c: *mut Client) -> Option<Box<RedrawScene>> {
    let client = &*c;
    let session = &*client.session();
    let winlink = &*session.current();
    let window_pointer = winlink.window();
    let mut bctx: RedrawBuildContext = RedrawBuildContext {
        c: ptr::null_mut(),
        model: None,
        window: None,
        ox: 0,
        oy: 0,
        sx: 0,
        sy: 0,
        ind: 0,
        cells: ptr::null_mut(),
    };
    let mut bc: *mut RedrawBuildCell = ptr::null_mut();
    let mut last: *mut RedrawBuildCell = ptr::null_mut();
    let mut r#type: RedrawSpanKind = RedrawSpanKind::REDRAW_SPAN_PANE;
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let mut x0: u32 = 0;
    if (*c)
        .flags
        .intersects(crate::app::server_client::ClientFlags::SUSPENDED)
    {
        return None;
    }
    redraw_set_context(c, &mut bctx);
    crate::log_debug!(
        "{}: building @{} scene ({}x{} {},{}; generation {})",
        LogBytes((*c).name()),
        (*window_pointer)
            .id
            .get(),
        bctx.sx,
        bctx.sy,
        bctx.ox,
        bctx.oy,
        (*window_pointer).redraw_scene_generation,
    );
    let _build_cells = redraw_build_cells(&raw mut bctx);
    let mut scene = Box::new(RedrawScene {
        c,
        model: (*window_pointer).model,
        window: (*window_pointer).key,
        lines: Vec::with_capacity(bctx.sy as usize),
        generation: (*window_pointer).redraw_scene_generation,
        sx: bctx.sx,
        sy: bctx.sy,
        ox: bctx.ox,
        oy: bctx.oy,
    });
    y = 0;
    while y < bctx.sy {
        let mut line = RedrawLine::default();
        x = 0;
        while x < bctx.sx {
            x0 = x;
            last = redraw_get_build_cell(&raw mut bctx, x, y);
            x += 1;
            while x < bctx.sx {
                bc = redraw_get_build_cell(&raw mut bctx, x, y);
                if redraw_compare_data(&*last, &*bc) == 0 {
                    break;
                }
                last = bc;
                x += 1;
            }
            bc = redraw_get_build_cell(&raw mut bctx, x0, y);
            r#type = (*bc)
                .data
                .r#type;
            line.spans[r#type.0 as usize].push(RedrawSpan {
                x: x0,
                width: x - x0,
                data: (*bc).data,
            });
        }
        scene
            .lines
            .push(line);
        y += 1;
    }
    crate::log_debug!(
        "{}: finished building @{} scene",
        LogBytes((*c).name()),
        (*window_pointer)
            .id
            .get()
    );
    Some(scene)
}
pub unsafe fn redraw_invalidate_scene(mut w: *mut Window) {
    // Wraps like C: this generation is a modular invalidation token, not a size.
    (*w).redraw_scene_generation = (*w)
        .redraw_scene_generation
        .wrapping_add(1);
}
pub unsafe fn redraw_invalidate_all_scenes() {
    let mut w: *mut Window = ptr::null_mut();
    w = windows_first();
    while !w.is_null() {
        redraw_invalidate_scene(w);
        w = windows_next(w);
    }
}
impl CoreState {
    unsafe fn take_client_redraw_scene(&self, client_key: ClientKey) -> Option<Box<RedrawScene>> {
        let core = self;
        let (c, mut scene) = core.with_registry_mut(|registry| {
            let client = registry.client_mut(client_key)?;
            Some((
                ptr::from_mut(&mut *client),
                client
                    .redraw_scene
                    .take(),
            ))
        })?;
        let client = &*c;
        let session = &*client.session();
        let winlink = &*session.current();
        let window_pointer = winlink.window();
        let mut ox: u32 = 0;
        let mut oy: u32 = 0;
        let mut sx: u32 = 0;
        let mut sy: u32 = 0;
        redraw_get_window_offset(c, &raw mut ox, &raw mut oy, &raw mut sx, &raw mut sy);
        let reason = match scene.as_deref() {
            None => c"missing".as_ptr(),
            Some(scene) if scene.window != (*window_pointer).key => c"window changed".as_ptr(),
            Some(scene) if scene.generation != (*window_pointer).redraw_scene_generation => {
                c"generation changed".as_ptr()
            }
            Some(scene) if scene.ox != ox || scene.oy != oy => c"offset changed".as_ptr(),
            Some(scene) if scene.sx != sx || scene.sy != sy => c"size changed".as_ptr(),
            Some(_) => ptr::null(),
        };
        if !reason.is_null() {
            crate::log_debug!(
                "{}: @{} scene invalid: {}",
                LogBytes((*c).name()),
                (*window_pointer)
                    .id
                    .get(),
                LogBytes::c_str(reason),
            );
            scene = redraw_make_scene(c);
        }
        scene
    }

    fn restore_client_redraw_scene(&self, client_key: ClientKey, scene: Box<RedrawScene>) {
        let mut scene = Some(scene);
        self.with_registry_mut(|registry| {
            let Some(client) = registry.client_mut(client_key) else {
                return;
            };
            if client
                .redraw_scene()
                .is_none()
            {
                client.redraw_scene = scene.take();
            }
        });
    }
}
unsafe fn redraw_draw_pane_span(
    mut dctx: *mut RedrawContext,
    mut span: *mut RedrawSpan,
    mut x: u32,
    mut y: u32,
    mut n: u32,
) {
    let mut scene: *mut RedrawScene = (*dctx).scene;
    let mut c: *mut Client = (*scene).c;
    let mut tty: *mut Tty = &raw mut (*c).tty;
    let mut wp: *mut Pane = (*scene).pane(
        (*span)
            .data
            .details
            .pane
            .pane,
    );
    let mut s: *mut Screen = (&*wp).screen();
    let mut defaults: Cell = Cell::default();
    let mut style_ctx: TtyStyleContext = TtyStyleContext {
        defaults: ptr::null(),
        palette: ptr::null_mut(),
        dim: 0,
        hyperlinks: ptr::null(),
    };
    let mut px: u32 = 0;
    let mut py: u32 = 0;
    tty_default_colours(&raw mut defaults, wp, &raw mut style_ctx.dim);
    style_ctx.defaults = &raw mut defaults;
    style_ctx.palette = &raw mut (*wp).palette;
    style_ctx.hyperlinks = (*s)
        .hyperlinks
        .as_ref()
        .map_or(ptr::null(), ptr::from_ref);
    px = (*span)
        .data
        .details
        .pane
        .px
        + (x - (*span).x);
    py = (*span)
        .data
        .details
        .pane
        .py;
    tty_draw_line(tty, s, px, py, n, x, y, &raw const style_ctx);
}
unsafe fn redraw_get_default_border_style(
    mut dctx: *mut RedrawContext,
    mut gc: *mut Cell,
    mut pane_lines_0: *mut PaneBorderLines,
) {
    let mut scene: *mut RedrawScene = (*dctx).scene;
    let mut c: *mut Client = (*scene).c;
    let mut s: *mut Session = (*c).session();
    let scene_state = &*scene;
    let window = &*scene_state.window();
    let mut dgc: *mut Cell = &raw mut (*dctx).default_gc;
    if !(*dctx).flags & REDRAW_DEFAULT_SET != 0 {
        let session = &*s;
        let mut ft = FormatTree::new_with_defaults(
            (*c).core_handle
                .expect("client missing core handle"),
            None,
            c,
            s,
            session.current(),
            ptr::null_mut(),
        );
        ptr::copy_nonoverlapping(&raw const grid_default_cell, dgc, 1);
        style_add(
            &mut *dgc,
            window
                .model()
                .state()
                .options(window.option_owner()),
            b"pane-border-style\0".as_ptr() as *const ::core::ffi::c_char,
            ptr::from_mut(&mut *ft),
        );
        let core = window.model();
        (*dctx).pane_lines =
            PaneBorderLines(option_number(core.state(), window.option_owner(), b"pane-border-lines") as u32);
        (*dctx).flags |= REDRAW_DEFAULT_SET;
    }
    ptr::copy_nonoverlapping(dgc, gc, 1);
    *pane_lines_0 = (*dctx).pane_lines;
}
unsafe fn redraw_get_pane_for_border_style(
    mut dctx: *mut RedrawContext,
    mut span: *mut RedrawSpan,
) -> *mut Pane {
    let mut active: *mut Pane = (*dctx).active_pane();
    if (*span)
        .data
        .r#type
        .0
        != RedrawSpanKind::REDRAW_SPAN_BORDER.0
    {
        return ptr::null_mut();
    }
    let border = (*span)
        .data
        .details
        .border;
    if border
        .style_pane
        .is_some()
    {
        return (*dctx).pane(border.style_pane);
    }
    if !active.is_null() && redraw_data_has_pane(&(*span).data, &*active) {
        return active;
    }
    if border
        .top_pane
        .is_some()
    {
        return (*dctx).pane(border.top_pane);
    }
    if border
        .bottom_pane
        .is_some()
    {
        return (*dctx).pane(border.bottom_pane);
    }
    if border
        .left_pane
        .is_some()
    {
        return (*dctx).pane(border.left_pane);
    }
    if border
        .right_pane
        .is_some()
    {
        return (*dctx).pane(border.right_pane);
    }
    return ptr::null_mut();
}
unsafe fn redraw_draw_border_arrow(mut dctx: *mut RedrawContext, mut span: *mut RedrawSpan, mut gc: *mut Cell) {
    let mut active: *mut Pane = (*dctx).active_pane();
    let mut ch: ::core::ffi::c_char = 0;
    if (*span)
        .data
        .r#type
        .0
        != RedrawSpanKind::REDRAW_SPAN_BORDER.0
        || active.is_null()
    {
        return;
    }
    if !(*span)
        .data
        .details
        .border
        .flags
        & REDRAW_BORDER_IS_ARROW
        != 0
    {
        return;
    }
    let active_key = Some((&*active).model_key());
    if (*span)
        .data
        .details
        .border
        .left_pane
        == active_key
    {
        ch = ',' as ::core::ffi::c_char;
    } else if (*span)
        .data
        .details
        .border
        .right_pane
        == active_key
    {
        ch = '+' as ::core::ffi::c_char;
    } else if (*span)
        .data
        .details
        .border
        .top_pane
        == active_key
    {
        ch = '-' as ::core::ffi::c_char;
    } else if (*span)
        .data
        .details
        .border
        .bottom_pane
        == active_key
    {
        ch = '.' as ::core::ffi::c_char;
    } else {
        return;
    }
    (*gc).character = Utf8Char::from_byte(ch as u8);
    (*gc)
        .attributes
        .insert(CellAttributes::CHARSET);
}
unsafe fn redraw_draw_border_span(
    mut dctx: *mut RedrawContext,
    mut span: *mut RedrawSpan,
    mut x: u32,
    mut y: u32,
    mut n: u32,
) {
    let mut scene: *mut RedrawScene = (*dctx).scene;
    let mut c: *mut Client = (*scene).c;
    let mut tty: *mut Tty = &raw mut (*c).tty;
    let mut w: *mut Window = (*scene).window();
    let mut wp: *mut Pane = ptr::null_mut();
    let mut gc: Cell = Cell::default();
    let mut pane_lines_0: PaneBorderLines = PaneBorderLines::PANE_LINES_SINGLE;
    let mut i: u32 = 0;
    let mut cell_type: u32 = 0;
    let mut isolates: i32 = 0;
    if (*span)
        .data
        .r#type
        .0
        != RedrawSpanKind::REDRAW_SPAN_BORDER.0
    {
        cell_type = CELL_NONE as u32;
    } else {
        wp = redraw_get_pane_for_border_style(dctx, span);
        cell_type = (*span)
            .data
            .details
            .border
            .cell_type as u32;
    }
    if wp.is_null() {
        redraw_get_default_border_style(dctx, &raw mut gc, &raw mut pane_lines_0);
        if (*span)
            .data
            .r#type
            .0
            == RedrawSpanKind::REDRAW_SPAN_OUTSIDE.0
        {
            window_get_fill_cell(w, 0, &raw mut gc);
        } else if (*span)
            .data
            .r#type
            .0
            == RedrawSpanKind::REDRAW_SPAN_EMPTY.0
        {
            window_get_fill_cell(w, 1, &raw mut gc);
        } else {
            if (*span)
                .data
                .r#type
                .0
                != RedrawSpanKind::REDRAW_SPAN_BORDER.0
            {
                pane_lines_0 = PaneBorderLines::PANE_LINES_SINGLE;
            }
            window_get_border_cell(ptr::null_mut(), pane_lines_0, cell_type as i32, &raw mut gc);
        }
    } else {
        window_pane_get_border_style(wp, c, &raw mut gc);
        window_pane_get_border_cell(wp, cell_type as i32, &raw mut gc);
    }
    if (*span)
        .data
        .r#type
        .0
        == RedrawSpanKind::REDRAW_SPAN_BORDER.0
        && !(*dctx)
            .marked_pane()
            .is_null()
        && redraw_data_has_pane(&(*span).data, &*(*dctx).marked_pane())
    {
        gc.attributes
            .toggle(CellAttributes::REVERSE);
    }
    redraw_draw_border_arrow(dctx, span, &raw mut gc);
    if cell_type == CELL_UD as u32 && (*dctx).flags & REDRAW_ISOLATES != 0 {
        isolates = 1;
    }
    tty_cursor(tty, x, y);
    if isolates != 0 {
        tty_puts(tty, REDRAW_END_ISOLATE.as_ptr());
    }
    i = 0;
    while i < n {
        tty_cell(tty, &raw mut gc, ptr::null());
        i += 1;
    }
    if isolates != 0 {
        tty_puts(tty, REDRAW_START_ISOLATE.as_ptr());
    }
}
unsafe fn redraw_draw_status_span(
    mut dctx: *mut RedrawContext,
    mut span: *mut RedrawSpan,
    mut x: u32,
    mut y: u32,
    mut n: u32,
) {
    let mut scene: *mut RedrawScene = (*dctx).scene;
    let mut c: *mut Client = (*scene).c;
    let mut tty: *mut Tty = &raw mut (*c).tty;
    let mut wp: *mut Pane = (*scene).pane(
        (*span)
            .data
            .details
            .status
            .pane,
    );
    let mut s: *mut Screen = &raw mut (*wp).status_screen;
    let mut px: u32 = 0;
    let screen = &*s;
    let grid = screen.grid();
    let mut sx: u32 = grid.width;
    px = (*span)
        .data
        .details
        .status
        .offset
        + (x - (*span).x);
    if px < sx {
        if n > sx - px {
            n = sx - px;
        }
        tty_draw_line(tty, s, px, 0, n, x, y, ptr::null());
    }
}
unsafe fn redraw_draw_scrollbar_span(
    mut dctx: *mut RedrawContext,
    mut span: *mut RedrawSpan,
    mut x: u32,
    mut y: u32,
    mut n: u32,
) {
    let mut scene: *mut RedrawScene = (*dctx).scene;
    let mut wp: *mut Pane = (*scene).pane(
        (*span)
            .data
            .details
            .scrollbar
            .pane,
    );
    let mut s: *mut Screen = (&*wp).screen();
    let scene_state = &*scene;
    let client = &mut *scene_state.c;
    let mut tty: *mut Tty = &raw mut client.tty;
    let mut sb_style: *mut Style = &raw mut (*wp).scrollbar_style;
    let mut gc: Cell = Cell::default();
    let mut slgc: Cell = Cell::default();
    let mut pad_gc: Cell = Cell::default();
    let mut gcp: *mut Cell = ptr::null_mut();
    let mut pct_view: f64 = 0.;
    let mut total_height: u32 = 0;
    let mut slider_h: u32 = 0;
    let mut slider_y: u32 = 0;
    let mut sb_h: u32 = (*span)
        .data
        .details
        .scrollbar
        .height;
    let mut sb_y: u32 = (*span)
        .data
        .details
        .scrollbar
        .y;
    let mut i: u32 = 0;
    let mut off: u32 = 0;
    let mut sb_w: u32 = 0;
    let mut sb_pad: u32 = 0;
    let mut cm_y: i32 = 0;
    let mut cm_size: i32 = 0;
    if window_pane_mode(wp) == WINDOW_PANE_NO_MODE {
        let screen = &*s;
        let grid = screen.grid();
        total_height = grid.height + grid.history_size;
        if total_height == 0 {
            return;
        }
        pct_view = f64::from(sb_h) / f64::from(total_height);
        slider_h = (f64::from(sb_h) * pct_view) as u32;
        slider_y = sb_h - slider_h;
    } else {
        if (*wp)
            .current_mode_id()
            .is_none()
        {
            return;
        }
        if window_copy_get_current_offset(wp, &raw mut cm_y as *mut u32, &raw mut cm_size as *mut u32) == 0 {
            return;
        }
        total_height = cm_size as u32 + sb_h;
        if total_height == 0 {
            return;
        }
        pct_view = f64::from(sb_h) / f64::from(total_height);
        slider_h = (f64::from(sb_h) * pct_view) as u32;
        slider_y = (f64::from(sb_h + 1) * (f64::from(cm_y) / f64::from(total_height))) as u32;
    }
    if slider_h < 1 {
        slider_h = 1;
    }
    if slider_y >= sb_h {
        slider_y = sb_h - 1;
    }
    (*wp).sb_slider_y = slider_y;
    (*wp).sb_slider_h = slider_h;
    gc = (*sb_style).cell;
    ptr::copy_nonoverlapping(&raw const gc, &raw mut slgc, 1);
    slgc.foreground = gc.background;
    slgc.background = gc.foreground;
    tty_default_colours(&raw mut pad_gc, wp, ptr::null_mut());
    sb_w = (*sb_style).scrollbar_width() as u32;
    sb_pad = (*sb_style).scrollbar_pad() as u32;
    off = x - (*span).x;
    tty_cursor(tty, x, y);
    i = 0;
    while i < n {
        's_143: {
            if (*span)
                .data
                .details
                .scrollbar
                .flags
                & REDRAW_SCROLLBAR_LEFT
                != 0
            {
                if off + i >= sb_w && off + i < sb_w + sb_pad {
                    tty_cell(tty, &raw mut pad_gc, ptr::null());
                    break 's_143;
                }
            } else if off + i < sb_pad {
                tty_cell(tty, &raw mut pad_gc, ptr::null());
                break 's_143;
            }
            if sb_y >= slider_y && sb_y < slider_y + slider_h {
                gcp = &raw mut slgc;
            } else {
                gcp = &raw mut gc;
            }
            tty_cell(tty, gcp, ptr::null());
        }
        i += 1;
    }
}
unsafe fn redraw_draw_menu_span(
    mut dctx: *mut RedrawContext,
    mut span: *mut RedrawSpan,
    mut x: u32,
    mut y: u32,
    mut n: u32,
) {
    let mut scene: *mut RedrawScene = (*dctx).scene;
    let scene_state = &*scene;
    let client = &mut *scene_state.c;
    let mut tty: *mut Tty = &raw mut client.tty;
    let mut s: *mut Screen = menu_screen(
        (*span)
            .data
            .details
            .menu
            .md,
    );
    let mut px: u32 = 0;
    px = (*span)
        .data
        .details
        .menu
        .px
        + (x - (*span).x);
    tty_draw_line(
        tty,
        s,
        px,
        (*span)
            .data
            .details
            .menu
            .py,
        n,
        x,
        y,
        ptr::null(),
    );
}
unsafe fn redraw_draw_span(mut dctx: *mut RedrawContext, span: &RedrawSpan, mut y: u32) {
    let mut scene: *mut RedrawScene = (*dctx).scene;
    let data = &span.data;
    let mut r#type: RedrawSpanKind = data.r#type;
    let mut c: *mut Client = (*scene).c;
    let mut tty: *mut Tty = &raw mut (*c).tty;
    if r#type.0 == RedrawSpanKind::REDRAW_SPAN_STATUS.0 {
        let status_pane = &*(*scene).pane(
            data.details
                .status
                .pane,
        );
        if !status_pane
            .flags
            .contains(crate::mux::window::PaneFlags::NEWSTATUS)
        {
            return;
        }
    }
    let span_pointer = ptr::from_ref(span).cast_mut();
    let ranges = tty_check_overlay_range(tty, span.x, y, span.width);
    let mut index = 0;
    while index
        < (*ranges)
            .ranges
            .len()
    {
        let range = (&(*ranges).ranges)[index];
        if range.nx != 0 {
            let x = range.px;
            let width = range.nx;
            match span
                .data
                .r#type
            {
                RedrawSpanKind::REDRAW_SPAN_PANE => {
                    redraw_draw_pane_span(dctx, span_pointer, x, y, width);
                }
                RedrawSpanKind::REDRAW_SPAN_BORDER
                | RedrawSpanKind::REDRAW_SPAN_EMPTY
                | RedrawSpanKind::REDRAW_SPAN_OUTSIDE => {
                    redraw_draw_border_span(dctx, span_pointer, x, y, width);
                }
                RedrawSpanKind::REDRAW_SPAN_STATUS => {
                    redraw_draw_status_span(dctx, span_pointer, x, y, width);
                }
                RedrawSpanKind::REDRAW_SPAN_SCROLLBAR => {
                    redraw_draw_scrollbar_span(dctx, span_pointer, x, y, width);
                }
                RedrawSpanKind::REDRAW_SPAN_MENU => {
                    redraw_draw_menu_span(dctx, span_pointer, x, y, width);
                }
                _ => {}
            }
        }
        index += 1;
    }
}
unsafe fn redraw_draw_pane_lines(mut dctx: *mut RedrawContext, mut wp: *mut Pane, mut flags: i32) {
    let mut scene: *mut RedrawScene = (*dctx).scene;
    let scene_state = &*scene;
    let pane_key = Some((&*wp).model_key());
    let mut cy: u32 = 0;
    let mut y: i32 = 0;
    let mut top: i32 = 0;
    let mut bottom: i32 = 0;
    top = (*wp).yoff - (*scene).oy as i32;
    if top < 0 {
        top = 0;
    }
    bottom = (*wp).yoff + (*wp).sy as i32 - (*scene).oy as i32;
    if bottom < 0 {
        bottom = 0;
    }
    if bottom > (*scene).sy as i32 {
        bottom = (*scene).sy as i32;
    }
    y = top;
    while y < bottom {
        let line = &scene_state.lines[y as usize];
        if (*dctx).flags & REDRAW_STATUS_TOP != 0 {
            cy = (*dctx).status_lines + y as u32;
        } else {
            cy = y as u32;
        }
        if flags & REDRAW_PANE != 0 {
            let spans = &line.spans[RedrawSpanKind::REDRAW_SPAN_PANE.0 as usize];
            for span in spans {
                if span
                    .data
                    .details
                    .pane
                    .pane
                    == pane_key
                {
                    redraw_draw_span(dctx, span, cy);
                }
            }
        }
        if flags & REDRAW_PANE_SCROLLBAR != 0 {
            let spans = &line.spans[RedrawSpanKind::REDRAW_SPAN_SCROLLBAR.0 as usize];
            for span in spans {
                if span
                    .data
                    .details
                    .scrollbar
                    .pane
                    == pane_key
                {
                    redraw_draw_span(dctx, span, cy);
                }
            }
        }
        y += 1;
    }
}
unsafe fn redraw_draw_lines(mut dctx: *mut RedrawContext, mut flags: i32) {
    let mut scene: *mut RedrawScene = (*dctx).scene;
    let scene_state = &*scene;
    let mut y: u32 = 0;
    let mut cy: u32 = 0;
    let mut r#type: u32 = 0;
    y = 0;
    while y < (*scene).sy {
        let line = &scene_state.lines[y as usize];
        if (*dctx).flags & REDRAW_STATUS_TOP != 0 {
            cy = (*dctx).status_lines + y;
        } else {
            cy = y;
        }
        r#type = 0;
        while r#type < REDRAW_SPAN_TYPES as u32 {
            's_38: {
                if !(flags == REDRAW_ALL) {
                    match r#type {
                        0 => {
                            if !flags & REDRAW_PANE != 0 {
                                break 's_38;
                            }
                        }
                        1 => {
                            if !flags & REDRAW_OUTSIDE != 0 {
                                break 's_38;
                            }
                        }
                        2 => {
                            if !flags & REDRAW_EMPTY != 0 {
                                break 's_38;
                            }
                        }
                        4 => {
                            if !flags & REDRAW_PANE_BORDER != 0 {
                                break 's_38;
                            }
                        }
                        3 => {
                            if !flags & REDRAW_PANE_STATUS != 0 {
                                break 's_38;
                            }
                        }
                        5 => {
                            if !flags & REDRAW_PANE_SCROLLBAR != 0 {
                                break 's_38;
                            }
                        }
                        6 => {
                            if !flags & REDRAW_MENU != 0 {
                                break 's_38;
                            }
                        }
                        _ => {
                            break 's_38;
                        }
                    }
                }
                for span in &line.spans[r#type as usize] {
                    redraw_draw_span(dctx, span, cy);
                }
            }
            r#type += 1;
        }
        y += 1;
    }
}
unsafe fn redraw_draw_menu_lines(mut dctx: *mut RedrawContext) {
    let mut scene: *mut RedrawScene = (*dctx).scene;
    let scene_state = &*scene;
    let mut y: u32 = 0;
    let mut cy: u32 = 0;
    y = 0;
    while y < (*scene).sy {
        let line = &scene_state.lines[y as usize];
        if (*dctx).flags & REDRAW_STATUS_TOP != 0 {
            cy = (*dctx).status_lines + y;
        } else {
            cy = y;
        }
        for span in &line.spans[RedrawSpanKind::REDRAW_SPAN_MENU.0 as usize] {
            redraw_draw_span(dctx, span, cy);
        }
        y += 1;
    }
}
unsafe fn redraw_pane_status_line(mut dctx: *mut RedrawContext, mut wp: *mut Pane, mut line: *mut u32) -> i32 {
    let mut scene: *mut RedrawScene = (*dctx).scene;
    let mut pane_status: i32 = 0;
    let mut wy: i32 = 0;
    pane_status = window_pane_get_pane_status(wp);
    if pane_status == PANE_STATUS_OFF {
        return 0;
    }
    if pane_status == PANE_STATUS_TOP {
        wy = (*wp).yoff - 1;
    } else {
        wy = (*wp).yoff + (*wp).sy as i32;
    }
    if wy < 0 || wy < (*scene).oy as i32 {
        return 0;
    }
    if wy as u32 - (*scene).oy >= (*scene).sy {
        return 0;
    }
    *line = wy as u32 - (*scene).oy;
    return 1;
}
unsafe fn redraw_pane_status_spans(mut dctx: *mut RedrawContext, mut wp: *mut Pane) -> (Vec<RedrawSpan>, u32) {
    let mut scene: *mut RedrawScene = (*dctx).scene;
    let pane_key = Some((&*wp).model_key());
    let mut y: u32 = 0;
    let mut width: u32 = 0;
    if redraw_pane_status_line(dctx, wp, &raw mut y) == 0 {
        return (Vec::new(), 0);
    }
    let scene_state = &*scene;
    let line = &scene_state.lines[y as usize];
    let mut pane_spans = Vec::new();
    for span in &line.spans[RedrawSpanKind::REDRAW_SPAN_STATUS.0 as usize] {
        if span
            .data
            .details
            .status
            .pane
            == pane_key
        {
            let end = span
                .data
                .details
                .status
                .offset
                + span.width;
            if end > width {
                width = end;
            }
            pane_spans.push(*span);
        }
    }
    (pane_spans, width)
}
unsafe fn redraw_set_draw_context(mut dctx: *mut RedrawContext, mut scene: *mut RedrawScene) {
    let mut c: *mut Client = (*scene).c;
    let mut s: *mut Session = (*c).session();
    let mut tty: *mut Tty = &raw mut (*c).tty;
    let mut lines: u32 = 0;
    ptr::write_bytes(dctx, 0, 1);
    (*dctx).scene = scene;
    (*dctx).model = (*scene).model;
    let marked = marked_pane_state();
    let session = &*s;
    if server_is_marked(s, session.current(), marked.pane()) != 0 {
        (*dctx).marked_pane = marked.pane_key();
    }
    let winlink = &*session.current();
    let window = &*winlink.window();
    (*dctx).active_pane = window.active_key();
    lines = status_line_size(c);
    let core = session.model();
    if option_number(core.state(), session.option_owner(), b"status-position") == 0 {
        (*dctx).flags |= REDRAW_STATUS_TOP;
    }
    (*dctx).status_lines = lines;
    if (*c)
        .flags
        .intersects(crate::app::server_client::ClientFlags::UTF8)
        && (*tty)
            .term()
            .has(crate::terminal::tty::TtyCode::TTYC_BIDI)
    {
        (*dctx).flags |= REDRAW_ISOLATES;
    }
}
unsafe fn redraw_draw_pane_prompt(mut dctx: *mut RedrawContext, mut wp: *mut Pane) {
    let mut scene: *mut RedrawScene = (*dctx).scene;
    let mut c: *mut Client = (*scene).c;
    let mut tty: *mut Tty = &raw mut (*c).tty;
    let mut screen: Screen = Screen::default();
    let mut ctx;
    let mut pdd = PromptDrawContext {
        cursor_x: ptr::null_mut(),
        area_x: 0,
        area_width: 0,
        prompt_line: 0,
    };
    let mut ox: i32 = (*scene).ox as i32;
    let mut oy: i32 = (*scene).oy as i32;
    let mut sx: i32 = (*scene).sx as i32;
    let mut sy: i32 = (*scene).sy as i32;
    let mut line: i32 = 0;
    let mut cy: i32 = 0;
    let mut px: i32 = 0;
    let mut offset: i32 = 0;
    let mut width: i32 = 0;
    let mut wy: i32 = 0;
    if (*wp)
        .prompt
        .is_none()
        || (*wp).sx == 0
        || (*wp).sy == 0
    {
        return;
    }
    if !(*dctx).flags & REDRAW_STATUS_TOP != 0 {
        wy = (*wp).yoff + (*wp).sy as i32 - 1;
    } else {
        wy = (*wp).yoff;
    }
    if wy < oy || wy >= oy + sy {
        return;
    }
    line = wy - oy;
    if (*dctx).flags & REDRAW_STATUS_TOP != 0 {
        cy = (*dctx).status_lines as i32 + line;
    } else {
        cy = line;
    }
    if (*wp).xoff + (*wp).sx as i32 <= ox || (*wp).xoff >= ox + sx {
        return;
    }
    if (*wp).xoff < ox {
        offset = ox - (*wp).xoff;
        px = 0;
    } else {
        offset = 0;
        px = (*wp).xoff - ox;
    }
    width = (*wp).sx as i32 - offset;
    if px + width > sx {
        width = sx - px;
    }
    screen.init((*wp).sx, 1, 0);
    ctx = ScreenWriter::start(&mut screen);
    pdd.cursor_x = &raw mut (*wp).prompt_cx;
    pdd.area_x = 0;
    pdd.area_width = (*wp).sx;
    pdd.prompt_line = 0;
    prompt_draw((*wp).prompt_ptr(), &mut ctx, &raw mut pdd);
    ctx.finish();
    tty_draw_line(tty, &raw mut screen, 0, offset as u32, width as u32, px as u32, cy as u32, ptr::null());
    screen.free();
}
impl CoreState {
    unsafe fn draw_client(&self, client_key: ClientKey, mut wp: *mut Pane, mut flags: i32) {
        let core = self;
        let mut dctx: RedrawContext = RedrawContext {
            scene: ptr::null_mut(),
            model: None,
            active_pane: None,
            marked_pane: None,
            status_lines: 0,
            pane_lines: PaneBorderLines::PANE_LINES_SINGLE,
            default_gc: Cell::ZEROED,
            flags: 0,
        };
        let Some(mut c) = core.with_registry_mut(|registry| {
            registry
                .client_mut(client_key)
                .map(ptr::from_mut)
        }) else {
            return;
        };
        let mut sl: *mut Screen = ptr::null_mut();
        let mut scene: *mut RedrawScene = ptr::null_mut();
        let mut r#loop: *mut Pane = ptr::null_mut();
        let mut width: u32 = 0;
        let mut i: u32 = 0;
        let mut y: u32 = 0;
        let mut lines: u32 = 0;
        let mut redraw: i32 = 0;
        if (*c)
            .flags
            .intersects(crate::app::server_client::ClientFlags::SUSPENDED)
        {
            return;
        }
        if flags & REDRAW_STATUS != 0 {
            if (*c)
                .message_string
                .is_some()
            {
                redraw = status_message_redraw(c);
            } else if (*c)
                .prompt
                .is_some()
            {
                redraw = core.redraw_status_prompt(client_key);
            } else {
                redraw = status_redraw(c);
            }
            if redraw == 0 && !(flags == REDRAW_ALL) {
                flags &= !REDRAW_STATUS;
                if flags == 0 {
                    return;
                }
            }
        }
        if log_get_level() != 0 {
            let Some(client_pointer) = core.with_registry_mut(|registry| {
                registry
                    .client_mut(client_key)
                    .map(ptr::from_mut)
            }) else {
                return;
            };
            c = client_pointer;
            let client = &*c;
            let session_pointer = client.session();
            let session = &*session_pointer;
            let winlink = &*session.current();
            let window_pointer = winlink.window();
            let redraw_flags = redraw_flags_to_string(flags);
            crate::log_debug!(
                "{}: starting @{} redraw ({})",
                LogBytes((*c).name()),
                (*window_pointer)
                    .id
                    .get(),
                LogBytes(&redraw_flags),
            );
        }
        let Some(client_pointer) = core.with_registry_mut(|registry| {
            registry
                .client_mut(client_key)
                .map(ptr::from_mut)
        }) else {
            return;
        };
        c = client_pointer;
        let client = &*c;
        let session_pointer = client.session();
        let session = &*session_pointer;
        let winlink = &*session.current();
        let window_pointer = winlink.window();
        let tty: *mut Tty = &raw mut (*c).tty;
        let Some(mut scene_owner) = core.take_client_redraw_scene(client_key) else {
            return;
        };
        scene = ptr::from_mut(scene_owner.as_mut());
        redraw_set_draw_context(&raw mut dctx, scene);
        if let Some(menu) = (&mut *window_pointer)
            .menu
            .as_deref_mut()
        {
            menu_update(ptr::from_mut(menu));
        }
        if flags & (REDRAW_PANE_BORDER | REDRAW_PANE_STATUS) != 0 {
            r#loop = crate::mux::window::window_pane_first((*scene).window());
            while !r#loop.is_null() {
                (*r#loop).border_gc_set = 0;
                (*r#loop).active_border_gc_set = 0;
                r#loop = crate::mux::window::window_pane_next((*scene).window(), r#loop);
            }
        }
        if flags & REDRAW_PANE_STATUS != 0 {
            redraw = 0;
            r#loop = crate::mux::window::window_pane_first((*scene).window());
            while !r#loop.is_null() {
                if flags == REDRAW_ALL {
                    (*r#loop)
                        .flags
                        .insert(crate::mux::window::PaneFlags::NEWSTATUS);
                } else {
                    (*r#loop)
                        .flags
                        .remove(crate::mux::window::PaneFlags::NEWSTATUS);
                }
                let (status_spans, status_width) = redraw_pane_status_spans(&raw mut dctx, r#loop);
                width = status_width;
                if width != 0 {
                    if window_make_pane_status(r#loop, c, width, &status_spans) != 0 {
                        (*r#loop)
                            .flags
                            .insert(crate::mux::window::PaneFlags::NEWSTATUS);
                        redraw = 1;
                    }
                }
                r#loop = crate::mux::window::window_pane_next((*scene).window(), r#loop);
            }
            if redraw == 0 && !(flags == REDRAW_ALL) {
                flags &= !REDRAW_PANE_STATUS;
                if flags == 0 {
                    core.restore_client_redraw_scene(client_key, scene_owner);
                    return;
                }
            }
        }
        if flags & REDRAW_PANE != 0 {
            if !wp.is_null() {
                if (*wp)
                    .base
                    .mode
                    .contains(ScreenMode::SYNC)
                {
                    screen_write_stop_sync(wp);
                }
                screen_write_clear_dirty(wp);
            } else {
                r#loop = crate::mux::window::window_pane_first((*scene).window());
                while !r#loop.is_null() {
                    if window_pane_is_visible(r#loop) != 0 {
                        if (*r#loop)
                            .base
                            .mode
                            .contains(ScreenMode::SYNC)
                        {
                            screen_write_stop_sync(r#loop);
                        }
                        screen_write_clear_dirty(r#loop);
                    }
                    r#loop = crate::mux::window::window_pane_next((*scene).window(), r#loop);
                }
            }
        }
        tty_sync_start(tty);
        tty_update_mode(
            tty,
            (*tty)
                .mode
                .difference(ScreenMode::CURSOR_MODES),
            ptr::null_mut(),
        );
        if !wp.is_null() {
            redraw_draw_pane_lines(&raw mut dctx, wp, flags);
        } else {
            redraw_draw_lines(&raw mut dctx, flags);
        }
        if flags & REDRAW_PANE != 0 {
            if !wp.is_null() {
                redraw_draw_pane_prompt(&raw mut dctx, wp);
            } else {
                r#loop = crate::mux::window::window_pane_first((*scene).window());
                while !r#loop.is_null() {
                    if window_pane_is_visible(r#loop) != 0 {
                        redraw_draw_pane_prompt(&raw mut dctx, r#loop);
                    }
                    r#loop = crate::mux::window::window_pane_next((*scene).window(), r#loop);
                }
            }
        }
        if (*window_pointer)
            .menu
            .is_some()
            && flags & REDRAW_MENU != 0
        {
            redraw_draw_menu_lines(&raw mut dctx);
        }
        if flags & REDRAW_STATUS != 0 {
            lines = dctx.status_lines;
            if (*c)
                .message_string
                .is_some()
                || (*c)
                    .prompt
                    .is_some()
            {
                lines = if lines == 0 { 1 } else { lines };
            }
            if dctx.flags & REDRAW_STATUS_TOP != 0 {
                y = 0;
            } else {
                // Terminal size replies may put the status area below a zero-height tty.
                y = (*tty)
                    .height
                    .wrapping_sub(lines);
            }
            sl = (*c)
                .status
                .active;
            i = 0;
            while i < lines {
                // The bottom status row can wrap into the top when the reported tty is too short.
                let ranges = tty_check_overlay_range(tty, 0, y.wrapping_add(i), (*tty).width);
                let mut index = 0;
                while index
                    < (*ranges)
                        .ranges
                        .len()
                {
                    let range = (&(*ranges).ranges)[index];
                    if range.nx != 0 {
                        tty_draw_line(tty, sl, range.px, i, range.nx, range.px, y.wrapping_add(i), ptr::null());
                    }
                    index += 1;
                }
                i += 1;
            }
        }
        if (&*c).has_overlay() && flags & REDRAW_OVERLAY != 0 {
            server_client_draw_overlay(c);
        }
        tty_reset(tty);
        crate::log_debug!("{}: finished @{} redraw", LogBytes((*c).name()), {
            let scene_state = &*scene;
            let window = &*scene_state.window();
            window
                .id
                .get()
        });
        core.restore_client_redraw_scene(client_key, scene_owner);
    }
}
pub unsafe fn redraw_get_status_border_cell_type(spans: &mut &[RedrawSpan], x: u32) -> i32 {
    let Some(first_span) = spans.first() else {
        return CELL_LR;
    };
    if first_span
        .data
        .r#type
        != RedrawSpanKind::REDRAW_SPAN_STATUS
    {
        return CELL_LR;
    }
    while let Some((span, remaining)) = spans.split_first() {
        let status = span
            .data
            .details
            .status;
        let start = status.offset;
        let end = start + span.width;
        if x >= start && x < end {
            return status.cell_type;
        }
        if start > x {
            break;
        }
        *spans = remaining;
    }
    CELL_LR
}
pub unsafe fn redraw_screen(mut c: *mut Client) {
    let client = &*c;
    let core = client
        .core_handle
        .expect("client missing core handle")
        .state();
    let client_key = client
        .model_key
        .expect("client missing model key");
    let mut flags: i32 = 0;
    if (*c)
        .flags
        .intersects(crate::app::server_client::ClientFlags::REDRAW_WINDOW)
    {
        if (*c)
            .flags
            .intersects(crate::app::server_client::ClientFlags::REDRAW_OVERLAY)
        {
            core.draw_client(client_key, ptr::null_mut(), REDRAW_ALL);
        } else {
            core.draw_client(client_key, ptr::null_mut(), REDRAW_ALL & !REDRAW_OVERLAY);
        }
    } else {
        if (*c)
            .flags
            .intersects(crate::app::server_client::ClientFlags::REDRAW_BORDERS)
        {
            flags |= REDRAW_PANE_BORDER | REDRAW_PANE_STATUS;
        }
        if (*c)
            .flags
            .intersects(crate::app::server_client::ClientFlags::REDRAW_STATUS)
        {
            flags |= REDRAW_STATUS | REDRAW_PANE_STATUS;
        }
        if (*c)
            .flags
            .intersects(crate::app::server_client::ClientFlags::REDRAW_OVERLAY)
        {
            flags |= REDRAW_OVERLAY;
        }
        if (*c)
            .flags
            .intersects(crate::app::server_client::ClientFlags::REDRAW_MENU)
        {
            flags |= REDRAW_MENU;
        }
        let client = &*c;
        let session = &*client.session();
        let winlink = &*session.current();
        let window = &*winlink.window();
        if window
            .menu
            .is_some()
        {
            flags |= REDRAW_MENU;
        }
        if flags != 0 {
            core.draw_client(client_key, ptr::null_mut(), flags);
        }
    };
}
pub unsafe fn redraw_pane(mut c: *mut Client, mut wp: *mut Pane) {
    let client = &*c;
    let core = client
        .core_handle
        .expect("client missing core handle")
        .state();
    let client_key = client
        .model_key
        .expect("client missing model key");
    core.draw_client(client_key, wp, REDRAW_PANE | REDRAW_PANE_SCROLLBAR);
    let Some(client_pointer) = core.with_registry_mut(|registry| {
        registry
            .client_mut(client_key)
            .map(ptr::from_mut)
    }) else {
        return;
    };
    c = client_pointer;
    let client = &*c;
    let session = &*client.session();
    let winlink = &*session.current();
    let window = &*winlink.window();
    if window
        .menu
        .is_some()
    {
        core.draw_client(client_key, ptr::null_mut(), REDRAW_MENU);
    }
}
pub unsafe fn redraw_pane_scrollbar(mut c: *mut Client, mut wp: *mut Pane) {
    let client = &*c;
    let core = client
        .core_handle
        .expect("client missing core handle")
        .state();
    let client_key = client
        .model_key
        .expect("client missing model key");
    core.draw_client(client_key, wp, REDRAW_PANE_SCROLLBAR);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status_span(offset: u32, width: u32, cell_type: i32) -> RedrawSpan {
        RedrawSpan {
            x: offset,
            width,
            data: RedrawSpanContent {
                r#type: RedrawSpanKind::REDRAW_SPAN_STATUS,
                details: RedrawSpanDetails {
                    status: RedrawStatusCell {
                        pane: None,
                        offset,
                        cell_type,
                    },
                },
            },
        }
    }

    #[test]
    fn border_left_of_window_and_scrolled_off_client_is_not_drawn() {
        assert_eq!(redraw_visible_axis(-1, 80, 0, 20), None);
        assert_eq!(redraw_visible_axis(0, 80, 5, 20), None);
        assert_eq!(redraw_visible_axis(5, 80, 5, 20), Some(0));
        assert_eq!(redraw_visible_axis(25, 80, 5, 20), None);
    }

    #[test]
    fn redraw_line_spans_start_empty_and_keep_append_order() {
        let line = RedrawLine::default();
        assert!(
            line.spans
                .iter()
                .all(Vec::is_empty)
        );

        let mut spans = Vec::new();
        spans.push(status_span(0, 2, CELL_LU));
        spans.push(status_span(4, 3, CELL_RD));
        assert_eq!(
            spans
                .iter()
                .map(|span| span.x)
                .collect::<Vec<_>>(),
            [0, 4]
        );

        let mut remaining = spans.as_slice();
        unsafe {
            assert_eq!(redraw_get_status_border_cell_type(&mut remaining, 0), CELL_LU);
            assert_eq!(redraw_get_status_border_cell_type(&mut remaining, 2), CELL_LR);
            assert_eq!(remaining.len(), 1);
            assert_eq!(redraw_get_status_border_cell_type(&mut remaining, 4), CELL_RD);
            let mut empty = &[][..];
            assert_eq!(redraw_get_status_border_cell_type(&mut empty, 0), CELL_LR);
        }
    }
}
