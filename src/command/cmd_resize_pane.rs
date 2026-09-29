pub use crate::app::server_client::Client;
use crate::app::server_fn::{server_redraw_window, server_redraw_window_borders, server_unzoom_window};
use crate::command::arguments::parse_number;
use crate::events::{Notification, NotificationData, events_fire};
use crate::platform::libc_bindings::free;
use crate::terminal::tty_keys::MouseEvent;
use std::ptr;

use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command, cmd_mouse_pane, cmd_mouse_window};
use crate::command::cmd_queue::CmdCtx;
use crate::mux::layout::{
    layout_fix_offsets, layout_fix_panes, layout_resize_floating_pane, layout_resize_floating_pane_to,
    layout_resize_layout, layout_resize_pane, layout_resize_pane_to, layout_search_by_border,
};
use crate::mux::model::LayoutNodeKey;
pub use crate::mux::session::Session;
pub use crate::mux::window::{LayoutCellKind, Pane, WinLink, Window};
use crate::mux::window::{
    window_get_pane_status, window_pane_is_floating, window_pane_scrollbar_reserve, window_redraw_active_switch,
    window_set_active_pane, window_unzoom, window_zoom,
};

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

pub use crate::platform::libc_bindings::{INT_MAX, INT_MIN};
pub const PANE_MINIMUM: i32 = 1 as i32;
pub const PANE_MAXIMUM: i32 = 10000 as i32;
pub const WINDOW_ZOOMED: i32 = 0x8 as i32;
pub const PANE_STATUS_TOP: i32 = 1;
pub const PANE_STATUS_BOTTOM: i32 = 2;
pub const PANE_SCROLLBARS_RIGHT: i32 = 0 as i32;
pub const PANE_SCROLLBARS_LEFT: i32 = 1 as i32;
use crate::command::cmd::CmdEntryFlags;
pub static cmd_resize_pane_entry: CommandEntry = CommandEntry {
    name: c"resize-pane",
    alias: Some(c"resizep"),
    args: ArgumentParseSpec {
        template: c"D::L::MR::Tt:U::x:y:Z",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-MTZ] [-D lines] [-L columns] [-R columns] [-U lines] [-x width] [-y height] [-t target-pane]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_resize_pane_exec,
};
unsafe fn cmd_resize_pane_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    // SAFETY: command arguments remain live for the command execution.
    let arguments = &*crate::command::cmd::cmd_get_args((command as *const Command).cast_mut());
    let target = ctx.target();
    let mut wp: *mut Pane = target.pane();
    let mut wl: *mut WinLink = target.winlink();
    let mut w: *mut Window = {
        let winlink = &*wl;
        winlink.window()
    };
    let mut layout_cell = (*wp).layout_cell();
    let mut r#type: LayoutCellKind = LayoutCellKind::LAYOUT_LEFTRIGHT;
    let flags: [u8; 4] = [b'U', b'D', b'L', b'R'];
    let mut cause: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut adjust: i32 = 0;
    let mut x: i32 = 0;
    let mut y: i32 = 0;
    let mut status: i32 = 0;
    let mut opposite: i32 = 0;
    if arguments.flag_count(b'T') != 0 {
        if (*wp)
            .current_mode_id()
            .is_some()
        {
            return Ok(CmdFlow::Normal);
        }
        let cursor_y = (*wp)
            .base
            .cursor_y;
        let grid = (*wp)
            .base
            .grid_mut();
        adjust = (grid.height - 1 - cursor_y) as i32;
        if adjust > grid.history_size as i32 {
            adjust = grid.history_size as i32;
        }
        grid.remove_history(adjust as u32);
        (*wp)
            .base
            .cursor_y += adjust as u32;
        (*wp)
            .flags
            .insert(crate::mux::window::PaneFlags::REDRAW);
        return Ok(CmdFlow::Normal);
    }
    if arguments.flag_count(b'M') != 0 {
        return cmd_resize_pane_mouse_update(ctx);
    }
    if arguments.flag_count(b'Z') != 0 {
        if (*w).flags & WINDOW_ZOOMED != 0 {
            window_unzoom(w, 1 as i32);
        } else {
            window_zoom(wp);
        }
        server_redraw_window(w);
        return Ok(CmdFlow::Normal);
    }
    server_unzoom_window(w);
    layout_cell = (*wp).layout_cell();
    if arguments.flag_count(b'x') != 0 {
        x = match arguments.percentage(
            b'x',
            0,
            PANE_MAXIMUM.into(),
            (*w).sx
                .into(),
        ) {
            Ok(value) => value as i32,
            Err(error) => {
                ctx.error_fmt(|message| {
                    message.bytes(b"width ");
                    message.bytes(error);
                });
                return Err(CmdError);
            }
        };
        if window_pane_is_floating(wp) != 0 {
            if layout_resize_floating_pane_to(&*wp, LayoutCellKind::LAYOUT_LEFTRIGHT, x as u32, &raw mut cause)
                != 0 as i32
            {
                ctx.error_fmt(|message| {
                    message.bytes(b"size ");
                    message.c_str(cause);
                });
                free(cause as *mut ::core::ffi::c_void);
                return Err(CmdError);
            }
        } else {
            layout_resize_pane_to(&*wp, LayoutCellKind::LAYOUT_LEFTRIGHT, x as u32);
        }
    }
    if arguments.flag_count(b'y') != 0 {
        y = match arguments.percentage(
            b'y',
            0,
            PANE_MAXIMUM.into(),
            (*w).sy
                .into(),
        ) {
            Ok(value) => value as i32,
            Err(error) => {
                ctx.error_fmt(|message| {
                    message.bytes(b"height ");
                    message.bytes(error);
                });
                return Err(CmdError);
            }
        };
        status = window_get_pane_status(w);
        match status {
            PANE_STATUS_TOP => {
                if y != INT_MAX && (*wp).yoff == 1 as i32 {
                    y += 1;
                }
            }
            PANE_STATUS_BOTTOM => {
                if y != INT_MAX && (*wp).yoff >= 0 && (*wp).yoff as u32 + (*wp).sy == (*w).sy - 1 {
                    y += 1;
                }
            }
            _ => {}
        }
        if window_pane_is_floating(wp) != 0 {
            if layout_resize_floating_pane_to(&*wp, LayoutCellKind::LAYOUT_TOPBOTTOM, y as u32, &raw mut cause)
                != 0 as i32
            {
                ctx.error_fmt(|message| {
                    message.bytes(b"size ");
                    message.c_str(cause);
                });
                free(cause as *mut ::core::ffi::c_void);
                return Err(CmdError);
            }
        } else {
            layout_resize_pane_to(&*wp, LayoutCellKind::LAYOUT_TOPBOTTOM, y as u32);
        }
    }
    for flag in flags {
        if arguments.flag_count(flag) == 0 {
            continue;
        }
        let argument: &[u8] = match arguments.get(flag) {
            Some(value) => value,
            None => {
                if arguments.count() == 0 {
                    b"1".as_slice()
                        .into()
                } else {
                    arguments
                        .string(0)
                        .expect("resize adjustment must be text")
                }
            }
        };
        adjust = match parse_number(argument, INT_MIN.into(), INT_MAX.into()) {
            Ok(value) => value as i32,
            Err(error) => {
                ctx.error_fmt(|message| {
                    message.bytes(b"adjustment ");
                    message.bytes(error);
                });
                return Err(CmdError);
            }
        };
        r#type = LayoutCellKind::LAYOUT_TOPBOTTOM;
        if flag == b'L' || flag == b'R' {
            r#type = LayoutCellKind::LAYOUT_LEFTRIGHT;
        }
        if window_pane_is_floating(wp) != 0 {
            if flag == b'L' || flag == b'U' {
                opposite = 1;
            }
            if layout_resize_floating_pane(&*wp, r#type, adjust, opposite != 0, &raw mut cause) != 0 {
                ctx.error_fmt(|message| {
                    message.bytes(b"adjustment ");
                    message.c_str(cause);
                });
                free(cause as *mut ::core::ffi::c_void);
                return Err(CmdError);
            }
        } else {
            if flag == b'L' || flag == b'U' {
                adjust = -adjust;
            }
            layout_resize_pane(&*wp, r#type, adjust, true);
        }
    }
    if let Some(cell) = layout_cell {
        if (*w)
            .layout
            .parent(cell)
            .is_some()
        {
            layout_fix_offsets(&mut *w);
        }
    }
    layout_fix_panes(&mut *w, None);
    events_fire(Notification::WindowLayoutChanged(NotificationData::for_window(&mut *w)));
    server_redraw_window(w);
    Ok(CmdFlow::Normal)
}
unsafe fn cmd_resize_pane_mouse_update(ctx: &CmdCtx<'_, '_>) -> CmdResult {
    let target = ctx.target();
    let event = &mut *ctx.event();
    let mut wp: *mut Pane = target.pane();
    let mut wl: *mut WinLink = target.winlink();
    let mut w: *mut Window = {
        let winlink = &*wl;
        winlink.window()
    };
    let mut c: *mut Client = ctx.client();
    let mut s: *mut Session = target.session();
    if !event
        .m
        .valid
    {
        return Ok(CmdFlow::Normal);
    }
    wp = cmd_mouse_pane(&raw mut event.m, &raw mut s, ptr::null_mut());
    if wp.is_null() || c.is_null() || (*c).session() != s {
        return Ok(CmdFlow::Normal);
    }
    if window_pane_is_floating(wp) == 0 {
        (*c).tty
            .mouse_drag_update = Some(cmd_resize_pane_mouse_resize_tiled);
        cmd_resize_pane_mouse_resize_tiled(c, &raw mut event.m);
        return Ok(CmdFlow::Normal);
    }
    window_redraw_active_switch(w, wp);
    window_set_active_pane(w, wp, 1 as i32);
    (*c).tty
        .mouse_drag_update = Some(cmd_resize_pane_mouse_resize_move_floating);
    cmd_resize_pane_mouse_resize_move_floating(c, &raw mut event.m);
    Ok(CmdFlow::Normal)
}
unsafe fn cmd_resize_pane_mouse_resize_move_floating(mut c: *mut Client, mut m: *mut MouseEvent) {
    let mut wl: *mut WinLink = ptr::null_mut();
    let mut w: *mut Window = ptr::null_mut();
    let mut wp: *mut Pane = ptr::null_mut();
    let mut layout_cell = None;
    let mut y: i32 = 0;
    let mut ly: i32 = 0;
    let mut x: i32 = 0;
    let mut lx: i32 = 0;
    let mut sx: i32 = 0;
    let mut sy: i32 = 0;
    let mut new_sx: i32 = 0;
    let mut new_sy: i32 = 0;
    let mut left: i32 = 0;
    let mut right: i32 = 0;
    let mut new_xoff: i32 = 0;
    let mut new_yoff: i32 = 0;
    let mut resizes: i32 = 0 as i32;
    wp = cmd_mouse_pane(m, ptr::null_mut(), &raw mut wl);
    if wp.is_null() {
        (*c).tty
            .mouse_drag_update = None;
        return;
    }
    let winlink = &*wl;
    w = winlink.window();
    layout_cell = (*wp).layout_cell();
    let cell = layout_cell.expect("pane must have a layout cell");
    let geometry = (*w)
        .layout
        .geometry(cell);
    sx = (*wp).sx as i32;
    sy = (*wp).sy as i32;
    left = (*wp).xoff - 1 as i32;
    right = (*wp).xoff + sx;
    if window_pane_scrollbar_reserve(wp) != 0 && (*w).sb_pos == PANE_SCROLLBARS_LEFT {
        left -= (*wp)
            .scrollbar_style
            .scrollbar_width()
            + (*wp)
                .scrollbar_style
                .scrollbar_pad();
    } else if window_pane_scrollbar_reserve(wp) != 0 && (*w).sb_pos == PANE_SCROLLBARS_RIGHT {
        right += (*wp)
            .scrollbar_style
            .scrollbar_width()
            + (*wp)
                .scrollbar_style
                .scrollbar_pad();
    }
    // Mouse reports may exceed i32; retain C's unsigned sum before signed drag deltas.
    y = (*m)
        .y
        .wrapping_add((*m).offset_y) as i32;
    x = (*m)
        .x
        .wrapping_add((*m).offset_x) as i32;
    if (*m).status_at == 0 as i32 && y >= (*m).status_lines as i32 {
        y -= (*m).status_lines as i32;
    } else if (*m).status_at > 0 as i32 && y >= (*m).status_at {
        y = (*m).status_at - 1 as i32;
    }
    ly = (*m)
        .last_y
        .wrapping_add((*m).offset_y) as i32;
    lx = (*m)
        .last_x
        .wrapping_add((*m).offset_x) as i32;
    if (*m).status_at == 0 as i32 && ly >= (*m).status_lines as i32 {
        ly -= (*m).status_lines as i32;
    } else if (*m).status_at > 0 as i32 && ly >= (*m).status_at {
        ly = (*m).status_at - 1 as i32;
    }
    if (lx == left || lx == left + 1 as i32) && ly == (*wp).yoff - 1 as i32 {
        new_sx = geometry.sx as i32 + (lx - x);
        if new_sx < PANE_MINIMUM {
            new_sx = PANE_MINIMUM;
        }
        new_sy = geometry.sy as i32 + (ly - y);
        if new_sy < PANE_MINIMUM {
            new_sy = PANE_MINIMUM;
        }
        new_xoff = x + 1 as i32;
        new_yoff = y + 1 as i32;
        (*w).layout
            .set_size(cell, new_sx as u32, new_sy as u32, new_xoff, new_yoff);
        resizes += 1;
    } else if (lx == right + 1 as i32 || lx == right) && ly == (*wp).yoff - 1 as i32 {
        new_sx = x - geometry.xoff;
        if new_sx < PANE_MINIMUM {
            new_sx = PANE_MINIMUM;
        }
        new_sy = geometry.sy as i32 + (ly - y);
        if new_sy < PANE_MINIMUM {
            new_sy = PANE_MINIMUM;
        }
        new_yoff = y + 1 as i32;
        (*w).layout
            .set_size(cell, new_sx as u32, new_sy as u32, geometry.xoff, new_yoff);
        resizes += 1;
    } else if (lx == left || lx == left + 1 as i32) && ly == (*wp).yoff + sy {
        new_sx = geometry.sx as i32 + (lx - x);
        if new_sx < PANE_MINIMUM {
            new_sx = PANE_MINIMUM;
        }
        new_sy = y - geometry.yoff;
        if new_sy < PANE_MINIMUM {
            return;
        }
        new_xoff = x + 1 as i32;
        (*w).layout
            .set_size(cell, new_sx as u32, new_sy as u32, new_xoff, geometry.yoff);
        resizes += 1;
    } else if (lx == right + 1 as i32 || lx == right) && ly == (*wp).yoff + sy {
        new_sx = x - geometry.xoff;
        if new_sx < PANE_MINIMUM {
            new_sx = PANE_MINIMUM;
        }
        new_sy = y - geometry.yoff;
        if new_sy < PANE_MINIMUM {
            new_sy = PANE_MINIMUM;
        }
        (*w).layout
            .set_size(cell, new_sx as u32, new_sy as u32, geometry.xoff, geometry.yoff);
        resizes += 1;
    } else if lx == right {
        new_sx = x - geometry.xoff;
        if new_sx < PANE_MINIMUM {
            return;
        }
        (*w).layout
            .set_size(cell, new_sx as u32, geometry.sy, geometry.xoff, geometry.yoff);
        resizes += 1;
    } else if lx == left {
        new_sx = geometry.sx as i32 + (lx - x);
        if new_sx < PANE_MINIMUM {
            return;
        }
        new_xoff = x + 1 as i32;
        (*w).layout
            .set_size(cell, new_sx as u32, geometry.sy, new_xoff, geometry.yoff);
        resizes += 1;
    } else if ly == (*wp).yoff + sy {
        new_sy = y - geometry.yoff;
        if new_sy < PANE_MINIMUM {
            return;
        }
        (*w).layout
            .set_size(cell, geometry.sx, new_sy as u32, geometry.xoff, geometry.yoff);
        resizes += 1;
    } else if ly == (*wp).yoff - 1 as i32 {
        new_xoff = geometry.xoff + (x - lx);
        new_yoff = y + 1 as i32;
        (*w).layout
            .set_size(cell, geometry.sx, geometry.sy, new_xoff, new_yoff);
        resizes += 1;
    }
    if resizes != 0 as i32 {
        layout_fix_panes(&mut *w, None);
        server_redraw_window(w);
        server_redraw_window_borders(w);
    }
}
unsafe fn cmd_resize_pane_mouse_resize_tiled(mut c: *mut Client, mut m: *mut MouseEvent) {
    let mut wl: *mut WinLink = ptr::null_mut();
    let mut w: *mut Window = ptr::null_mut();
    let mut y: u32 = 0;
    let mut ly: u32 = 0;
    let mut x: u32 = 0;
    let mut lx: u32 = 0;
    const OFFSETS: [[i32; 2]; 5] = [[0, 0], [0, 1], [1, 0], [0, -1], [-1, 0]];
    let mut cells: [Option<LayoutNodeKey>; 5] = [None; 5];
    let mut ncells: u32 = 0;
    let mut resizes: u32 = 0;
    let mut r#type: LayoutCellKind = LayoutCellKind::LAYOUT_LEFTRIGHT;
    wl = cmd_mouse_window(m, ptr::null_mut());
    if wl.is_null() {
        (*c).tty
            .mouse_drag_update = None;
        return;
    }
    let winlink = &*wl;
    w = winlink.window();
    // Wraps like C: mouse reports can be unbounded before the window offset is applied.
    y = (*m)
        .y
        .wrapping_add((*m).offset_y);
    x = (*m)
        .x
        .wrapping_add((*m).offset_x);
    if (*m).status_at == 0 as i32 && y >= (*m).status_lines {
        y -= (*m).status_lines;
    } else if (*m).status_at > 0 as i32 && y >= (*m).status_at as u32 {
        y = ((*m).status_at - 1 as i32) as u32;
    }
    ly = (*m)
        .last_y
        .wrapping_add((*m).offset_y);
    lx = (*m)
        .last_x
        .wrapping_add((*m).offset_x);
    if (*m).status_at == 0 as i32 && ly >= (*m).status_lines {
        ly -= (*m).status_lines;
    } else if (*m).status_at > 0 as i32 && ly >= (*m).status_at as u32 {
        ly = ((*m).status_at - 1 as i32) as u32;
    }
    for offset in OFFSETS {
        // Wraps like C: external mouse coordinates may cross either unsigned border.
        let border_x = lx.wrapping_add_signed(offset[0]);
        let border_y = ly.wrapping_add_signed(offset[1]);
        let window = &mut *w;
        let key = match window.layout_root() {
            Some(root) => layout_search_by_border(&window.layout, root, border_x, border_y),
            None => None,
        };
        let Some(cell) = key else {
            continue;
        };
        let stored = ncells as usize;
        if cells[..stored].contains(&Some(cell)) {
            continue;
        }
        cells[stored] = Some(cell);
        ncells += 1;
    }
    if ncells == 0 {
        return;
    }
    let stored = ncells as usize;
    for cell in &cells[..stored] {
        let cell = cell.expect("stored border cell");
        let parent = (*w)
            .layout
            .parent(cell)
            .expect("border cell must have a parent");
        r#type = (*w)
            .layout
            .kind(parent);
        if y != ly && r#type.0 == LayoutCellKind::LAYOUT_TOPBOTTOM.0 {
            layout_resize_layout(&mut *w, cell, r#type, super::assign_i32(i64::from(y) - i64::from(ly)), false);
            resizes += 1;
        } else if x != lx && r#type.0 == LayoutCellKind::LAYOUT_LEFTRIGHT.0 {
            layout_resize_layout(&mut *w, cell, r#type, super::assign_i32(i64::from(x) - i64::from(lx)), false);
            resizes += 1;
        }
    }
    if resizes != 0 as u32 {
        server_redraw_window(w);
    }
}
