pub use crate::app::server_client::{client, key_event};
use crate::app::server_client::{
    server_client_clear_overlay, server_client_overlay_range, server_client_set_overlay, server_client_unref,
};
use crate::app::server_fn::server_redraw_client;
use crate::app::tmux::global_w_options;
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_continue, cmdq_get_client};
use crate::config::options::{OptionStore, options_get_number};
pub use crate::format::format_tree;
use crate::format::{format_create_defaults, format_free};
pub use crate::mux::session::session;

pub use crate::mux::window::visible_ranges;

use crate::terminal::colour::{Colour, ColourPalette};
use crate::terminal::grid::{Cell, CellAttributes, grid_default_cell};
pub use crate::terminal::input::InputParser;
use crate::terminal::input::{input_free, input_init_bytes, input_parse_screen, input_take_replies};
use crate::terminal::input_keys::{input_key_bytes, input_key_get_mouse};
pub use crate::terminal::screen::Screen;
use crate::terminal::screen::{screen_free, screen_init, screen_resize, screen_set_default_cursor};
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::screen_write::{
    screen_write_box, screen_write_clearscreen, screen_write_cursormove, screen_write_fast_copy,
};
use crate::terminal::style::{Style, style_apply, style_parse};
use crate::terminal::tty::TtyContextFlags;
use crate::terminal::tty::tty_resize;
pub use crate::terminal::tty::{tty, tty_ctx, tty_ctx_redraw_cb, tty_ctx_set_client_cb, tty_style_ctx};
use crate::terminal::tty_draw::tty_draw_line;
use crate::terminal::tty_keys::MouseEvent;
pub use crate::ui::menu::box_lines;
use core::ffi::CStr;
use std::ptr;

pub use crate::environment::Environment;

use crate::platform::xmalloc::xstrdup;
pub use crate::process::job::job;
use crate::process::job::{
    JobCallbacks, JobHandle, job_free, job_get_status, job_resize, job_run, job_take_output, job_write,
};

use crate::config::key_string::{Key, KeyModifiers};
use crate::platform::libc_bindings::{free, memcpy};
pub type popup_close_cb = Option<unsafe extern "C" fn(i32, *mut ::core::ffi::c_void) -> ()>;
pub struct popup_data {
    pub c: *mut client,
    pub item: *mut cmdq_item,
    pub flags: i32,
    pub title: *mut ::core::ffi::c_char,
    pub style: *mut ::core::ffi::c_char,
    pub border_style: *mut ::core::ffi::c_char,
    pub border_cell: Cell,
    pub border_lines: box_lines,
    pub s: Screen,
    pub defaults: Cell,
    pub palette: ColourPalette,
    pub r: visible_ranges,
    pub job: JobHandle,
    pub ictx: *mut InputParser,
    pub status: i32,
    pub cb: popup_close_cb,
    pub arg: *mut ::core::ffi::c_void,
    pub close: i32,
    pub px: u32,
    pub py: u32,
    pub sx: u32,
    pub sy: u32,
    pub ppx: u32,
    pub ppy: u32,
    pub psx: u32,
    pub psy: u32,
    pub dragging: PopupDrag,
    pub dx: i64,
    pub dy: i64,
    pub lx: u32,
    pub ly: u32,
    pub lb: u32,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PopupDrag {
    Off,
    Move,
    Size,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum PopupBorder {
    None,
    Left,
    Right,
    Top,
    Bottom,
}
pub use crate::platform::libc_bindings::SIGHUP;
pub const MOUSE_MASK_BUTTONS: i32 = 195;
pub const MOUSE_MASK_SHIFT: i32 = 4;
pub const MOUSE_MASK_META: i32 = 8;
pub const MOUSE_MASK_CTRL: i32 = 16;
pub const MOUSE_MASK_DRAG: i32 = 32;
pub const MOUSE_MASK_MODIFIERS: i32 = MOUSE_MASK_SHIFT | MOUSE_MASK_META | MOUSE_MASK_CTRL;
pub const MOUSE_BUTTON_1: i32 = 0;
pub const MOUSE_BUTTON_3: i32 = 2;
pub const CLIENT_REDRAWOVERLAY: i32 = 0x2000000;
pub const JOB_NOWAIT: i32 = 1;
pub const JOB_KEEPWRITE: i32 = 2;
pub const JOB_PTY: i32 = 4;
pub const JOB_DEFAULTSHELL: i32 = 8;
pub const POPUP_CLOSEEXIT: i32 = 1;
pub const POPUP_CLOSEEXITZERO: i32 = 2;
pub const POPUP_CLOSEANYKEY: i32 = 4;
fn popup_interior_size(width: u32, height: u32) -> Option<(u32, u32)> {
    if width < 3 || height < 3 {
        return None;
    }
    Some((width - 2, height - 2))
}

unsafe fn popup_free(pd: *mut popup_data) {
    server_client_unref((*pd).c);
    if !(*pd)
        .job
        .is_null()
    {
        job_free(
            (*pd)
                .job
                .get(),
        );
    }
    if !(*pd)
        .ictx
        .is_null()
    {
        input_free((*pd).ictx);
    }
    free(
        (*pd)
            .r
            .ranges as *mut ::core::ffi::c_void,
    );
    screen_free(&raw mut (*pd).s);
    free((*pd).title as *mut ::core::ffi::c_void);
    free((*pd).style as *mut ::core::ffi::c_void);
    free((*pd).border_style as *mut ::core::ffi::c_void);
    drop(Box::from_raw(pd));
}
unsafe fn popup_reapply_styles(popup: &mut popup_data) {
    let mut c: *mut client = popup.c;
    let mut s: *mut session = (*c).session;
    let mut o: *mut OptionStore = ptr::null_mut();
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut sytmp: Style = Style::default();
    if s.is_null() {
        return;
    }
    let session = &*s;
    let winlink = &*session.current();
    let window = &*winlink.window();
    o = window.options;
    ft = format_create_defaults(
        (*c).core_handle
            .expect("client missing core handle"),
        ptr::null_mut(),
        c,
        s,
        session.current(),
        ptr::null_mut(),
    );
    memcpy(
        &raw mut popup.defaults as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        size_of::<Cell>(),
    );
    style_apply(&raw mut popup.defaults, o, b"popup-style\0".as_ptr() as *const ::core::ffi::c_char, ft);
    if !popup
        .style
        .is_null()
    {
        sytmp = Style::from(grid_default_cell);
        if style_parse(&mut sytmp, popup.defaults, CStr::from_ptr(popup.style).to_bytes()).is_ok() {
            popup
                .defaults
                .foreground = sytmp
                .cell
                .foreground;
            popup
                .defaults
                .background = sytmp
                .cell
                .background;
        }
    }
    popup
        .defaults
        .attributes = CellAttributes::empty();
    memcpy(
        &raw mut popup.border_cell as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        size_of::<Cell>(),
    );
    style_apply(
        &raw mut popup.border_cell,
        o,
        b"popup-border-style\0".as_ptr() as *const ::core::ffi::c_char,
        ft,
    );
    if !popup
        .border_style
        .is_null()
    {
        sytmp = Style::from(grid_default_cell);
        if style_parse(&mut sytmp, popup.border_cell, CStr::from_ptr(popup.border_style).to_bytes()).is_ok() {
            popup
                .border_cell
                .foreground = sytmp
                .cell
                .foreground;
            popup
                .border_cell
                .background = sytmp
                .cell
                .background;
        }
    }
    popup
        .border_cell
        .attributes = CellAttributes::empty();
    format_free(ft);
}
unsafe fn popup_redraw_cb(mut ttyctx: *const tty_ctx) {
    let mut pd: *mut popup_data = (*ttyctx).callback_data as *mut popup_data;
    let popup = &*pd;
    let client = &mut *popup.c;
    client.flags |= CLIENT_REDRAWOVERLAY as u64;
}
unsafe fn popup_set_client_cb(mut ttyctx: *mut tty_ctx, mut c: *mut client) -> i32 {
    let mut pd: *mut popup_data = (*ttyctx).callback_data as *mut popup_data;
    if c != (*pd).c {
        return 0;
    }
    let popup = &*pd;
    let client = &*popup.c;
    if client.flags & CLIENT_REDRAWOVERLAY as u64 != 0 {
        return 0;
    }
    (*ttyctx).visible_x = 0;
    (*ttyctx).visible_y = 0;
    (*ttyctx).visible_width = (*c)
        .tty
        .width;
    (*ttyctx).visible_height = (*c)
        .tty
        .height;
    if (*pd)
        .border_lines
        .0
        == box_lines::BOX_LINES_NONE.0
    {
        (*ttyctx).window_offset_x = i32::try_from((*pd).px).unwrap();
        (*ttyctx).offset_x = (*ttyctx).window_offset_x;
        (*ttyctx).window_offset_y = i32::try_from((*pd).py).unwrap();
        (*ttyctx).offset_y = (*ttyctx).window_offset_y;
    } else {
        (*ttyctx).window_offset_x = i32::try_from((*pd).px + 1).unwrap();
        (*ttyctx).offset_x = (*ttyctx).window_offset_x;
        (*ttyctx).window_offset_y = i32::try_from((*pd).py + 1).unwrap();
        (*ttyctx).offset_y = (*ttyctx).window_offset_y;
    }
    return 1;
}
unsafe fn popup_init_ctx_cb(mut ctx: *mut ScreenWriter, mut ttyctx: *mut tty_ctx) {
    let mut pd: *mut popup_data = (*ctx).callback_data as *mut popup_data;
    memcpy(
        &raw mut (*ttyctx).defaults as *mut ::core::ffi::c_void,
        &raw mut (*pd).defaults as *const ::core::ffi::c_void,
        size_of::<Cell>(),
    );
    (*ttyctx)
        .flags
        .remove(TtyContextFlags::WINDOW_BIGGER);
    (*ttyctx)
        .style
        .defaults = &raw mut (*ttyctx).defaults;
    (*ttyctx)
        .style
        .palette = &raw mut (*pd).palette;
    (*ttyctx).redraw = Some(popup_redraw_cb as unsafe fn(*const tty_ctx)) as tty_ctx_redraw_cb;
    (*ttyctx).set_client =
        Some(popup_set_client_cb as unsafe fn(*mut tty_ctx, *mut client) -> i32) as tty_ctx_set_client_cb;
    (*ttyctx).callback_data = pd as *mut ::core::ffi::c_void;
}
unsafe extern "C" fn popup_mode_cb(
    _c: *mut client,
    pd: *mut popup_data,
    mut cx: *mut u32,
    mut cy: *mut u32,
) -> *mut Screen {
    if (*pd)
        .border_lines
        .0
        == box_lines::BOX_LINES_NONE.0
    {
        *cx = (*pd).px
            + (*pd)
                .s
                .cursor_x;
        *cy = (*pd).py
            + (*pd)
                .s
                .cursor_y;
    } else {
        *cx = (*pd).px
            + 1
            + (*pd)
                .s
                .cursor_x;
        *cy = (*pd).py
            + 1
            + (*pd)
                .s
                .cursor_y;
    }
    return &raw mut (*pd).s;
}
unsafe extern "C" fn popup_check_cb(
    _c: *mut client,
    pd: *mut popup_data,
    mut px: u32,
    mut py: u32,
    mut nx: u32,
) -> *mut crate::mux::window::visible_ranges {
    let mut r: *mut visible_ranges = &raw mut (*pd).r;
    server_client_overlay_range((*pd).px, (*pd).py, (*pd).sx, (*pd).sy, px, py, nx, r);
    return r as *mut crate::mux::window::visible_ranges;
}
unsafe extern "C" fn popup_draw_cb(mut c: *mut client, pd: *mut popup_data) {
    let mut tty: *mut tty = &raw mut (*c).tty;
    let mut s: Screen = Screen::default();
    let mut ctx = ScreenWriter::default();
    let mut i: u32 = 0;
    let px: u32 = (*pd).px;
    let py: u32 = (*pd).py;
    let mut defaults: Cell = Cell::default();
    let mut style_ctx: tty_style_ctx = tty_style_ctx {
        defaults: ptr::null(),
        palette: ptr::null_mut(),
        dim: 0,
        hyperlinks: ptr::null_mut(),
    };
    popup_reapply_styles(&mut *pd);
    screen_init(&raw mut s, (*pd).sx, (*pd).sy, 0);
    if let Some(links) = &(*pd)
        .s
        .hyperlinks
    {
        s.hyperlinks = Some(links.clone());
    }
    ctx = ScreenWriter::start(&raw mut s);
    screen_write_clearscreen(&raw mut ctx, Colour::Default);
    if (*pd)
        .border_lines
        .0
        == box_lines::BOX_LINES_NONE.0
    {
        screen_write_cursormove(&raw mut ctx, Some(0), Some(0), false);
        screen_write_fast_copy(&raw mut ctx, &raw mut (*pd).s, 0, 0, (*pd).sx, (*pd).sy);
    } else if let Some((inner_width, inner_height)) = popup_interior_size((*pd).sx, (*pd).sy) {
        screen_write_box(
            &raw mut ctx,
            (*pd).sx,
            (*pd).sy,
            (*pd).border_lines,
            &raw mut (*pd).border_cell,
            (*pd).title,
        );
        screen_write_cursormove(&raw mut ctx, Some(1), Some(1), false);
        screen_write_fast_copy(&raw mut ctx, &raw mut (*pd).s, 0, 0, inner_width, inner_height);
    }
    ctx.finish();
    memcpy(
        &raw mut defaults as *mut ::core::ffi::c_void,
        &raw mut (*pd).defaults as *const ::core::ffi::c_void,
        size_of::<Cell>(),
    );
    if defaults.foreground == Colour::Default {
        defaults.foreground = (*pd)
            .palette
            .foreground;
    }
    if defaults.background == Colour::Default {
        defaults.background = (*pd)
            .palette
            .background;
    }
    style_ctx.defaults = &raw mut defaults;
    style_ctx.palette = &raw mut (*pd).palette;
    style_ctx.dim = 0;
    style_ctx.hyperlinks = s.hyperlinks_ptr();
    (*c).overlay_check = None;
    (*c).overlay_data = ptr::null_mut();
    i = 0;
    while i < (*pd).sy {
        tty_draw_line(tty, &raw mut s, 0, i, (*pd).sx, px, py + i, &raw const style_ctx);
        i += 1;
    }
    screen_free(&raw mut s);
    (*c).overlay_check = Some(popup_check_cb);
    (*c).overlay_data = pd;
}
unsafe extern "C" fn popup_free_cb(_c: *mut client, pd: *mut popup_data) {
    let mut item: *mut cmdq_item = (*pd).item;
    if (*pd)
        .cb
        .is_some()
    {
        (*pd)
            .cb
            .expect("non-null function pointer")((*pd).status, (*pd).arg);
    }
    if !item.is_null() {
        if !cmdq_get_client(item).is_null()
            && (*cmdq_get_client(item))
                .session
                .is_null()
        {
            (*cmdq_get_client(item)).retval = (*pd).status;
        }
        cmdq_continue(item);
    }
    popup_free(pd);
}
unsafe extern "C" fn popup_resize_cb(mut c: *mut client, pd: *mut popup_data) {
    let mut tty: *mut tty = &raw mut (*c).tty;
    if pd.is_null() {
        return;
    }
    if (*pd).psy > (*tty).height {
        (*pd).sy = (*tty).height;
    } else {
        (*pd).sy = (*pd).psy;
    }
    if (*pd).psx > (*tty).width {
        (*pd).sx = (*tty).width;
    } else {
        (*pd).sx = (*pd).psx;
    }
    if (*pd).ppy > (*tty).height - (*pd).sy {
        (*pd).py = (*tty).height - (*pd).sy;
    } else {
        (*pd).py = (*pd).ppy;
    }
    if (*pd).ppx > (*tty).width - (*pd).sx {
        (*pd).px = (*tty).width - (*pd).sx;
    } else {
        (*pd).px = (*pd).ppx;
    }
    if (*pd)
        .border_lines
        .0
        == box_lines::BOX_LINES_NONE.0
    {
        screen_resize(&raw mut (*pd).s, (*pd).sx, (*pd).sy, false);
        if !(*pd)
            .job
            .is_null()
        {
            job_resize(
                (*pd)
                    .job
                    .get(),
                (*pd).sx,
                (*pd).sy,
            );
        }
    } else if let Some((inner_width, inner_height)) = popup_interior_size((*pd).sx, (*pd).sy) {
        screen_resize(&raw mut (*pd).s, inner_width, inner_height, false);
        if !(*pd)
            .job
            .is_null()
        {
            job_resize(
                (*pd)
                    .job
                    .get(),
                inner_width,
                inner_height,
            );
        }
    }
}
// The grab point can lie left or above the popup after a clipped drag.
fn popup_drag_axis(mouse: u32, grab_offset: i64, size: u32, client_size: u32) -> (u32, i64) {
    // A negative C u_int offset was observed as a position above the mouse
    // range on the next event, pinning the popup to the leading edge.
    let c_grab_offset = if grab_offset < 0 {
        i64::from(u32::MAX) + 1 + grab_offset
    } else {
        grab_offset
    };
    let desired = i64::from(mouse) - c_grab_offset;
    let last_position = i64::from(client_size) - i64::from(size);
    let position = desired.clamp(0, last_position.max(0));
    (u32::try_from(position).unwrap(), i64::from(mouse) - position)
}

unsafe fn popup_handle_drag(mut c: *mut client, mut pd: *mut popup_data, mut m: *mut MouseEvent) {
    let mut px: u32 = 0;
    let mut py: u32 = 0;
    if (*m).button & MOUSE_MASK_DRAG as u32 == 0 {
        (*pd).dragging = PopupDrag::Off;
    } else if (*pd).dragging == PopupDrag::Move {
        let (next_x, next_dx) = popup_drag_axis(
            (*m).x,
            (*pd).dx,
            (*pd).sx,
            (*c).tty
                .width,
        );
        let (next_y, next_dy) = popup_drag_axis(
            (*m).y,
            (*pd).dy,
            (*pd).sy,
            (*c).tty
                .height,
        );
        px = next_x;
        py = next_y;
        (*pd).px = px;
        (*pd).py = py;
        (*pd).dx = next_dx;
        (*pd).dy = next_dy;
        (*pd).ppx = px;
        (*pd).ppy = py;
        server_redraw_client(c);
    } else if (*pd).dragging == PopupDrag::Size {
        if (*pd)
            .border_lines
            .0
            == box_lines::BOX_LINES_NONE.0
        {
            if (*m).x < (*pd).px + 1 {
                return;
            }
            if (*m).y < (*pd).py + 1 {
                return;
            }
        } else {
            if (*m).x < (*pd).px + 3 {
                return;
            }
            if (*m).y < (*pd).py + 3 {
                return;
            }
        }
        (*pd).sx = (*m).x - (*pd).px;
        (*pd).sy = (*m).y - (*pd).py;
        (*pd).psx = (*pd).sx;
        (*pd).psy = (*pd).sy;
        if (*pd)
            .border_lines
            .0
            == box_lines::BOX_LINES_NONE.0
        {
            screen_resize(&raw mut (*pd).s, (*pd).sx, (*pd).sy, false);
            if !(*pd)
                .job
                .is_null()
            {
                job_resize(
                    (*pd)
                        .job
                        .get(),
                    (*pd).sx,
                    (*pd).sy,
                );
            }
        } else {
            screen_resize(&raw mut (*pd).s, (*pd).sx - 2, (*pd).sy - 2, false);
            if !(*pd)
                .job
                .is_null()
            {
                job_resize(
                    (*pd)
                        .job
                        .get(),
                    (*pd).sx - 2,
                    (*pd).sy - 2,
                );
            }
        }
        server_redraw_client(c);
    }
}
unsafe extern "C" fn popup_key_cb(mut c: *mut client, pd: *mut popup_data, mut event: *mut key_event) -> i32 {
    let mut m: *mut MouseEvent = &raw mut (*event).m;
    let mut px: u32 = 0;
    let mut py: u32 = 0;
    let mut border = PopupBorder::None;
    's_123: {
        if (*event)
            .key
            .is_mouse()
        {
            if (*pd).dragging != PopupDrag::Off {
                popup_handle_drag(c, pd, m);
            } else {
                if (*pd).sx == 0
                    || (*pd).sy == 0
                    || (*m).x < (*pd).px
                    || (*m).x - (*pd).px >= (*pd).sx
                    || (*m).y < (*pd).py
                    || (*m).y - (*pd).py >= (*pd).sy
                {
                    return 0;
                }
                if (*pd)
                    .border_lines
                    .0
                    != box_lines::BOX_LINES_NONE.0
                {
                    if (*m).x == (*pd).px {
                        border = PopupBorder::Left;
                    } else if (*m).x - (*pd).px == (*pd).sx - 1 {
                        border = PopupBorder::Right;
                    } else if (*m).y == (*pd).py {
                        border = PopupBorder::Top;
                    } else if (*m).y - (*pd).py == (*pd).sy - 1 {
                        border = PopupBorder::Bottom;
                    }
                }
                if !((*m).button & MOUSE_MASK_MODIFIERS as u32 == 0
                    && (*m).button & MOUSE_MASK_BUTTONS as u32 == MOUSE_BUTTON_3 as u32
                    && (border == PopupBorder::Left || border == PopupBorder::Top))
                {
                    if (*m).button & MOUSE_MASK_MODIFIERS as u32 == MOUSE_MASK_META as u32
                        || border != PopupBorder::None && (*m).last_button & MOUSE_MASK_DRAG as u32 == 0
                    {
                        if (*m).button & MOUSE_MASK_DRAG as u32 != 0 {
                            if (*m).last_button & MOUSE_MASK_BUTTONS as u32 == MOUSE_BUTTON_1 as u32 {
                                (*pd).dragging = PopupDrag::Move;
                            } else if (*m).last_button & MOUSE_MASK_BUTTONS as u32 == MOUSE_BUTTON_3 as u32 {
                                (*pd).dragging = PopupDrag::Size;
                            }
                            (*pd).dx = i64::from((*m).last_x) - i64::from((*pd).px);
                            (*pd).dy = i64::from((*m).last_y) - i64::from((*pd).py);
                        }
                    } else {
                        break 's_123;
                    }
                }
            }
            (*pd).lx = (*m).x;
            (*pd).ly = (*m).y;
            (*pd).lb = (*m).button;
            return 0;
        }
    }
    if ((*pd).flags & (POPUP_CLOSEEXIT | POPUP_CLOSEEXITZERO) == 0
        || (*pd)
            .job
            .is_null())
        && ((*event).key == Key::from_char('\u{1b}') || (*event).key == Key::from_char('c') | KeyModifiers::CTRL)
    {
        return 1;
    }
    if (*pd)
        .job
        .is_null()
        && (*pd).flags & POPUP_CLOSEANYKEY != 0
        && !(*event)
            .key
            .is_mouse()
        && !(*event)
            .key
            .is_paste()
    {
        return 1;
    }
    if !(*pd)
        .job
        .is_null()
    {
        if (*event)
            .key
            .is_mouse()
        {
            if (*pd)
                .border_lines
                .0
                == box_lines::BOX_LINES_NONE.0
            {
                px = (*m).x - (*pd).px;
                py = (*m).y - (*pd).py;
            } else {
                // C forwards a border event as UINT_MAX on that axis; the
                // mouse encoder maps this to its off-screen coordinate.
                px = (*m).x - (*pd).px;
                py = (*m).y - (*pd).py;
                px = if px == 0 { u32::MAX } else { px - 1 };
                py = if py == 0 { u32::MAX } else { py - 1 };
            }
            let Some(bytes) = input_key_get_mouse(&(*pd).s, &*m, px, py) else {
                return 0;
            };
            let _ = job_write(
                (*pd)
                    .job
                    .get(),
                &bytes,
            );
            return 0;
        }
        let bytes = input_key_bytes(&(*pd).s, (*event).key);
        let _ = job_write(
            (*pd)
                .job
                .get(),
            &bytes,
        );
    }
    return 0;
}
unsafe fn popup_job_update_cb(
    mut job: *mut job,
    pd: *mut popup_data,
    _io: &mut crate::app::driver::IoContext<'_>,
) {
    let mut c: *mut client = (*pd).c;
    let mut s: *mut Screen = &raw mut (*pd).s;
    let bytes = job_take_output(job);
    if bytes.is_empty() {
        return;
    }
    (*c).overlay_check = None;
    (*c).overlay_data = ptr::null_mut();
    input_parse_screen(
        (*pd).ictx,
        s,
        Some(popup_init_ctx_cb),
        pd as *mut ::core::ffi::c_void,
        bytes.as_ptr(),
        bytes.len(),
    );
    (*c).overlay_check = Some(popup_check_cb);
    (*c).overlay_data = pd;
    let replies = input_take_replies((*pd).ictx);
    if !replies.is_empty() {
        let _ = job_write(job, &replies);
    }
}
unsafe fn popup_job_complete_cb(
    job: *mut job,
    pd: *mut popup_data,
    _io: &mut crate::app::driver::IoContext<'_>,
) {
    let mut status: i32 = 0;
    status = job_get_status(job);
    if status & 0x7f == 0 {
        (*pd).status = (status & 0xff00) >> 8;
    } else if (((status & 0x7f) + 1) as i8 as i32) >> 1 > 0 {
        (*pd).status = status & 0x7f;
    } else {
        (*pd).status = 0;
    }
    (*pd).job = JobHandle::NULL;
    if (*pd).flags & POPUP_CLOSEEXIT != 0 || (*pd).flags & POPUP_CLOSEEXITZERO != 0 && (*pd).status == 0 {
        server_client_clear_overlay((*pd).c);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn popup_present(mut c: *mut client) -> i32 {
    return ((*c)
        .overlay_draw
        .is_some_and(|draw| {
            ptr::fn_addr_eq(draw, popup_draw_cb as unsafe extern "C" fn(*mut client, *mut popup_data) -> ())
        })) as i32;
}

pub(crate) unsafe fn popup_input_ctx(c: *mut client) -> *mut InputParser {
    if popup_present(c) == 0
        || (*c)
            .overlay_data
            .is_null()
    {
        return ptr::null_mut();
    }
    let popup = (*c).overlay_data;
    (*popup).ictx
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn popup_modify(
    mut c: *mut client,
    mut title: *const ::core::ffi::c_char,
    mut style: *const ::core::ffi::c_char,
    mut border_style: *const ::core::ffi::c_char,
    mut lines: box_lines,
    mut flags: i32,
) -> i32 {
    let mut pd: *mut popup_data = (*c).overlay_data;
    let mut sytmp: Style = Style::default();
    if !title.is_null() {
        if !(*pd)
            .title
            .is_null()
        {
            free((*pd).title as *mut ::core::ffi::c_void);
        }
        (*pd).title = xstrdup(title);
    }
    if !border_style.is_null() {
        free((*pd).border_style as *mut ::core::ffi::c_void);
        (*pd).border_style = xstrdup(border_style);
        sytmp = Style::from((*pd).border_cell);
        if style_parse(&mut sytmp, (*pd).border_cell, CStr::from_ptr(border_style).to_bytes()).is_ok() {
            (*pd)
                .border_cell
                .foreground = sytmp
                .cell
                .foreground;
            (*pd)
                .border_cell
                .background = sytmp
                .cell
                .background;
        }
    }
    if !style.is_null() {
        free((*pd).style as *mut ::core::ffi::c_void);
        (*pd).style = xstrdup(style);
        sytmp = Style::from((*pd).defaults);
        if style_parse(&mut sytmp, (*pd).defaults, CStr::from_ptr(style).to_bytes()).is_ok() {
            (*pd)
                .defaults
                .foreground = sytmp
                .cell
                .foreground;
            (*pd)
                .defaults
                .background = sytmp
                .cell
                .background;
        }
    }
    if lines.0 != box_lines::BOX_LINES_DEFAULT.0 {
        if lines.0 == box_lines::BOX_LINES_NONE.0
            && (*pd)
                .border_lines
                .0
                != lines.0
        {
            screen_resize(&raw mut (*pd).s, (*pd).sx, (*pd).sy, true);
            job_resize(
                (*pd)
                    .job
                    .get(),
                (*pd).sx,
                (*pd).sy,
            );
        } else if (*pd)
            .border_lines
            .0
            == box_lines::BOX_LINES_NONE.0
            && (*pd)
                .border_lines
                .0
                != lines.0
        {
            if let Some((inner_width, inner_height)) = popup_interior_size((*pd).sx, (*pd).sy) {
                screen_resize(&raw mut (*pd).s, inner_width, inner_height, true);
                job_resize(
                    (*pd)
                        .job
                        .get(),
                    inner_width,
                    inner_height,
                );
            }
        }
        (*pd).border_lines = lines;
        tty_resize(&raw mut (*c).tty);
    }
    if flags != -1 {
        (*pd).flags = flags;
    }
    server_redraw_client(c);
    return 0;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn popup_display(
    io: &mut crate::app::driver::IoContext<'_>,
    mut flags: i32,
    mut lines: box_lines,
    mut item: *mut cmdq_item,
    mut px: u32,
    mut py: u32,
    mut sx: u32,
    mut sy: u32,
    mut env: *mut Environment,
    mut shellcmd: *const ::core::ffi::c_char,
    mut argc: i32,
    mut argv: *mut *mut ::core::ffi::c_char,
    mut cwd: *const ::core::ffi::c_char,
    mut title: *const ::core::ffi::c_char,
    mut c: *mut client,
    mut s: *mut session,
    mut style: *const ::core::ffi::c_char,
    mut border_style: *const ::core::ffi::c_char,
    mut cb: popup_close_cb,
    mut arg: *mut ::core::ffi::c_void,
) -> i32 {
    let mut pd: *mut popup_data = ptr::null_mut();
    let mut jx: u32 = 0;
    let mut jy: u32 = 0;
    let mut o: *mut OptionStore = ptr::null_mut();
    let mut sytmp: Style = Style::default();
    if !s.is_null() {
        let session = &*s;
        let winlink = &*session.current();
        let window = &*winlink.window();
        o = window.options;
    } else {
        let client = &*c;
        let session = &*client.session;
        let winlink = &*session.current();
        let window = &*winlink.window();
        o = window.options;
    }
    if lines.0 == box_lines::BOX_LINES_DEFAULT.0 {
        lines = box_lines(
            options_get_number(o, b"popup-border-lines\0".as_ptr() as *const ::core::ffi::c_char) as i32
        );
    }
    if lines.0 == box_lines::BOX_LINES_NONE.0 {
        if sx < 1 || sy < 1 {
            return -1;
        }
        jx = sx;
        jy = sy;
    } else {
        let Some((inner_width, inner_height)) = popup_interior_size(sx, sy) else {
            return -1;
        };
        jx = inner_width;
        jy = inner_height;
    }
    if (*c)
        .tty
        .width
        < sx
        || (*c)
            .tty
            .height
            < sy
    {
        return -1;
    }
    pd = Box::into_raw(Box::new(popup_data {
        c,
        item,
        flags,
        title: ptr::null_mut(),
        style: ptr::null_mut(),
        border_style: ptr::null_mut(),
        border_cell: Cell::default(),
        border_lines: lines,
        s: Screen::default(),
        defaults: Cell::default(),
        palette: ColourPalette::default(),
        r: visible_ranges {
            ranges: ptr::null_mut(),
            used: 0,
            size: 0,
        },
        job: JobHandle::NULL,
        ictx: ptr::null_mut(),
        status: 128 + SIGHUP,
        cb,
        arg,
        close: 0,
        px,
        py,
        sx,
        sy,
        ppx: px,
        ppy: py,
        psx: sx,
        psy: sy,
        dragging: PopupDrag::Off,
        dx: 0,
        dy: 0,
        lx: 0,
        ly: 0,
        lb: 0,
    }));
    if !title.is_null() {
        (*pd).title = xstrdup(title);
    }
    if !style.is_null() {
        (*pd).style = xstrdup(style);
    }
    if !border_style.is_null() {
        (*pd).border_style = xstrdup(border_style);
    }
    let popup = &*pd;
    let client = &mut *popup.c;
    client.references += 1;
    memcpy(
        &raw mut (*pd).border_cell as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        size_of::<Cell>(),
    );
    style_apply(
        &raw mut (*pd).border_cell,
        o,
        b"popup-border-style\0".as_ptr() as *const ::core::ffi::c_char,
        ptr::null_mut(),
    );
    if !border_style.is_null() {
        sytmp = Style::from(grid_default_cell);
        if style_parse(&mut sytmp, (*pd).border_cell, CStr::from_ptr(border_style).to_bytes()).is_ok() {
            (*pd)
                .border_cell
                .foreground = sytmp
                .cell
                .foreground;
            (*pd)
                .border_cell
                .background = sytmp
                .cell
                .background;
        }
    }
    (*pd)
        .border_cell
        .attributes = CellAttributes::empty();
    screen_init(&raw mut (*pd).s, jx, jy, 0);
    screen_set_default_cursor(&raw mut (*pd).s, global_w_options);
    (*pd)
        .palette
        .update_from_options(global_w_options);
    memcpy(
        &raw mut (*pd).defaults as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        size_of::<Cell>(),
    );
    style_apply(
        &raw mut (*pd).defaults,
        o,
        b"popup-style\0".as_ptr() as *const ::core::ffi::c_char,
        ptr::null_mut(),
    );
    if !style.is_null() {
        sytmp = Style::from(grid_default_cell);
        if style_parse(&mut sytmp, (*pd).defaults, CStr::from_ptr(style).to_bytes()).is_ok() {
            (*pd)
                .defaults
                .foreground = sytmp
                .cell
                .foreground;
            (*pd)
                .defaults
                .background = sytmp
                .cell
                .background;
        }
    }
    (*pd)
        .defaults
        .attributes = CellAttributes::empty();
    (*pd).job = JobHandle::new(job_run(
        io,
        shellcmd,
        argc,
        argv,
        env,
        s,
        cwd,
        JobCallbacks {
            update: Some(Box::new(move |job, io| popup_job_update_cb(job, pd, io))),
            complete: Some(Box::new(move |job, io| popup_job_complete_cb(job, pd, io))),
            ..JobCallbacks::default()
        },
        JOB_NOWAIT | JOB_PTY | JOB_KEEPWRITE | JOB_DEFAULTSHELL,
        i32::try_from(jx).unwrap(),
        i32::try_from(jy).unwrap(),
    ));
    if (*pd)
        .job
        .is_null()
    {
        popup_free(pd);
        return -1;
    }
    (*pd).ictx = input_init_bytes(
        (*c).core_handle
            .expect("popup client missing core owner"),
        ptr::null_mut(),
        &raw mut (*pd).palette,
        c,
    );
    server_client_set_overlay(
        c,
        0,
        Some(popup_check_cb),
        Some(popup_mode_cb),
        Some(popup_draw_cb),
        Some(popup_key_cb),
        Some(popup_free_cb),
        Some(popup_resize_cb),
        pd,
    );
    return 0;
}

#[cfg(test)]
mod tests {
    use super::{popup_drag_axis, popup_interior_size};

    #[test]
    fn bordered_popup_has_no_drawable_interior_below_three_cells() {
        assert_eq!(popup_interior_size(2, 4), None);
        assert_eq!(popup_interior_size(4, 2), None);
        assert_eq!(popup_interior_size(3, 3), Some((1, 1)));
    }

    #[test]
    fn drag_clips_to_client_and_retains_signed_grab_offset() {
        assert_eq!(popup_drag_axis(1, 4, 6, 12), (0, 1));
        assert_eq!(popup_drag_axis(11, 1, 6, 12), (6, 5));
        assert_eq!(popup_drag_axis(2, -2, 6, 12), (0, 2));
    }
}
