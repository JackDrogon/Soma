pub use crate::app::server_client::{client, key_event};
use crate::app::server_fn::{server_redraw_window, server_redraw_window_borders, server_unzoom_window};
pub use crate::command::cmd_find::cmd_find_state;
use crate::events::events_fire_window;
use crate::platform::libc_bindings::{free, strtonum};
use crate::terminal::tty_keys::MouseEvent;

use crate::command::arguments::Args;
use crate::command::arguments::{args_count, args_get, args_has, args_percentage, args_string};
pub use crate::command::cmd::{cmd, cmd_retval};
use crate::command::cmd::{cmd_get_args, cmd_mouse_pane, cmd_mouse_window};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_client, cmdq_get_event, cmdq_get_target};
use crate::mux::layout::{
    layout_fix_offsets, layout_fix_panes, layout_resize_floating_pane, layout_resize_floating_pane_to,
    layout_resize_layout, layout_resize_pane, layout_resize_pane_to, layout_search_by_border, layout_set_size,
};
pub use crate::mux::session::session;
pub use crate::mux::window::{layout_cell, layout_type, window, window_pane, winlink};
use crate::mux::window::{
    window_get_pane_status, window_pane_is_floating, window_pane_scrollbar_reserve, window_redraw_active_switch,
    window_set_active_pane, window_unzoom, window_zoom,
};
use crate::terminal::grid::Grid;
use crate::terminal::grid::grid_remove_history;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

pub use crate::platform::libc_bindings::{INT_MAX, INT_MIN, u_char, u_int};
pub const PANE_MINIMUM: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const PANE_MAXIMUM: ::core::ffi::c_int = 10000 as ::core::ffi::c_int;
pub const PANE_REDRAW: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const WINDOW_ZOOMED: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const PANE_STATUS_TOP: ::core::ffi::c_int = 1;
pub const PANE_STATUS_BOTTOM: ::core::ffi::c_int = 2;
pub const PANE_SCROLLBARS_RIGHT: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const PANE_SCROLLBARS_LEFT: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
use crate::command::cmd::{CmdEntryFlags, legacy_exec};
pub static cmd_resize_pane_entry: cmd_entry = cmd_entry {
    name: c"resize-pane",
    alias: Some(c"resizep"),
    args: args_parse {
        template: c"D::L::MR::Tt:U::x:y:Z",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-MTZ] [-D lines] [-L columns] [-R columns] [-U lines] [-x width] [-y height] [-t target-pane]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: legacy_exec!(cmd_resize_pane_exec),
};
unsafe extern "C" fn cmd_resize_pane_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut Args = cmd_get_args(self_0);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut wp: *mut window_pane = (*target).wp;
    let mut wl: *mut winlink = (*target).wl;
    let mut w: *mut window = (*wl).window;
    let mut lc: *mut layout_cell = (*wp).layout_cell;
    let mut r#type: layout_type = layout_type::LAYOUT_LEFTRIGHT;
    let mut errstr: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut argval: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let flags: [::core::ffi::c_char; 4] = [
        'U' as ::core::ffi::c_char,
        'D' as ::core::ffi::c_char,
        'L' as ::core::ffi::c_char,
        'R' as ::core::ffi::c_char,
    ];
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut flag: ::core::ffi::c_char = 0;
    let mut adjust: ::core::ffi::c_int = 0;
    let mut x: ::core::ffi::c_int = 0;
    let mut y: ::core::ffi::c_int = 0;
    let mut status: ::core::ffi::c_int = 0;
    let mut opposite: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut i: ::core::ffi::c_ulong = 0;
    let mut gd: *mut Grid = (*wp)
        .base
        .grid;
    if args_has(args, 'T' as u_char) != 0 {
        if !(*wp)
            .modes
            .tqh_first
            .is_null()
        {
            return cmd_retval::CMD_RETURN_NORMAL;
        }
        adjust = (*(*wp)
            .base
            .grid)
            .height
            .wrapping_sub(1 as u_int)
            .wrapping_sub(
                (*wp)
                    .base
                    .cursor_y,
            ) as ::core::ffi::c_int;
        if adjust > (*gd).history_size as ::core::ffi::c_int {
            adjust = (*gd).history_size as ::core::ffi::c_int;
        }
        grid_remove_history(gd, adjust as u_int);
        (*wp)
            .base
            .cursor_y = (*wp)
            .base
            .cursor_y
            .wrapping_add(adjust as u_int);
        (*wp).flags |= PANE_REDRAW;
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if args_has(args, 'M' as u_char) != 0 {
        return cmd_resize_pane_mouse_update(self_0, item, io);
    }
    if args_has(args, 'Z' as u_char) != 0 {
        if (*w).flags & WINDOW_ZOOMED != 0 {
            window_unzoom(w, 1 as ::core::ffi::c_int);
        } else {
            window_zoom(wp);
        }
        server_redraw_window(w);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    server_unzoom_window(w);
    lc = (*wp).layout_cell as *mut layout_cell;
    if args_has(args, 'x' as u_char) != 0 {
        x = args_percentage(
            args,
            'x' as u_char,
            0 as ::core::ffi::c_longlong,
            PANE_MAXIMUM as ::core::ffi::c_longlong,
            (*w).sx as ::core::ffi::c_longlong,
            &raw mut cause,
        ) as ::core::ffi::c_int;
        if !cause.is_null() {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"width ");
                message.c_str(cause);
            });
            free(cause as *mut ::core::ffi::c_void);
            return cmd_retval::CMD_RETURN_ERROR;
        }
        if window_pane_is_floating(wp) != 0 {
            if layout_resize_floating_pane_to(wp, layout_type::LAYOUT_LEFTRIGHT, x as u_int, &raw mut cause)
                != 0 as ::core::ffi::c_int
            {
                cmdq_error_fmt(item, |message| {
                    message.bytes(b"size ");
                    message.c_str(cause);
                });
                free(cause as *mut ::core::ffi::c_void);
                return cmd_retval::CMD_RETURN_ERROR;
            }
        } else {
            layout_resize_pane_to(wp, layout_type::LAYOUT_LEFTRIGHT, x as u_int);
        }
    }
    if args_has(args, 'y' as u_char) != 0 {
        y = args_percentage(
            args,
            'y' as u_char,
            0 as ::core::ffi::c_longlong,
            PANE_MAXIMUM as ::core::ffi::c_longlong,
            (*w).sy as ::core::ffi::c_longlong,
            &raw mut cause,
        ) as ::core::ffi::c_int;
        if !cause.is_null() {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"height ");
                message.c_str(cause);
            });
            free(cause as *mut ::core::ffi::c_void);
            return cmd_retval::CMD_RETURN_ERROR;
        }
        status = window_get_pane_status(w);
        match status {
            PANE_STATUS_TOP => {
                if y != INT_MAX && (*wp).yoff == 1 as ::core::ffi::c_int {
                    y += 1;
                }
            }
            PANE_STATUS_BOTTOM => {
                if y != INT_MAX
                    && ((*wp).yoff as u_int).wrapping_add((*wp).sy)
                        == (*w)
                            .sy
                            .wrapping_sub(1 as u_int)
                {
                    y += 1;
                }
            }
            _ => {}
        }
        if window_pane_is_floating(wp) != 0 {
            if layout_resize_floating_pane_to(wp, layout_type::LAYOUT_TOPBOTTOM, y as u_int, &raw mut cause)
                != 0 as ::core::ffi::c_int
            {
                cmdq_error_fmt(item, |message| {
                    message.bytes(b"size ");
                    message.c_str(cause);
                });
                free(cause as *mut ::core::ffi::c_void);
                return cmd_retval::CMD_RETURN_ERROR;
            }
        } else {
            layout_resize_pane_to(wp, layout_type::LAYOUT_TOPBOTTOM, y as u_int);
        }
    }
    i = 0 as ::core::ffi::c_ulong;
    while (i as usize)
        < ::core::mem::size_of::<[::core::ffi::c_char; 4]>()
            .wrapping_div(::core::mem::size_of::<::core::ffi::c_char>())
    {
        flag = flags[i as usize];
        if args_has(args, flag as u_char) != 0 {
            argval = args_get(args, flag as u_char);
            if argval.is_null() {
                if args_count(args) == 0 as u_int {
                    argval = b"1\0".as_ptr() as *const ::core::ffi::c_char;
                } else {
                    argval = args_string(args, 0 as u_int);
                }
            }
            adjust = strtonum(
                argval,
                INT_MIN as ::core::ffi::c_longlong,
                INT_MAX as ::core::ffi::c_longlong,
                &raw mut errstr,
            ) as ::core::ffi::c_int;
            if !errstr.is_null() {
                cmdq_error_fmt(item, |message| {
                    message.bytes(b"adjustment ");
                    message.c_str(errstr);
                });
                return cmd_retval::CMD_RETURN_ERROR;
            }
            r#type = layout_type::LAYOUT_TOPBOTTOM;
            if flag as ::core::ffi::c_int == 'L' as ::core::ffi::c_int
                || flag as ::core::ffi::c_int == 'R' as ::core::ffi::c_int
            {
                r#type = layout_type::LAYOUT_LEFTRIGHT;
            }
            if window_pane_is_floating(wp) != 0 {
                if flag as ::core::ffi::c_int == 'L' as ::core::ffi::c_int
                    || flag as ::core::ffi::c_int == 'U' as ::core::ffi::c_int
                {
                    opposite = 1 as ::core::ffi::c_int;
                }
                if layout_resize_floating_pane(wp, r#type, adjust, opposite, &raw mut cause)
                    != 0 as ::core::ffi::c_int
                {
                    cmdq_error_fmt(item, |message| {
                        message.bytes(b"adjustment ");
                        message.c_str(cause);
                    });
                    free(cause as *mut ::core::ffi::c_void);
                    return cmd_retval::CMD_RETURN_ERROR;
                }
            } else {
                if flag as ::core::ffi::c_int == 'L' as ::core::ffi::c_int
                    || flag as ::core::ffi::c_int == 'U' as ::core::ffi::c_int
                {
                    adjust = -adjust;
                }
                layout_resize_pane(wp, r#type, adjust, 1 as ::core::ffi::c_int);
            }
        }
        i = i.wrapping_add(1);
    }
    if !(*lc)
        .parent
        .is_null()
    {
        layout_fix_offsets(w);
    }
    layout_fix_panes(w, ::core::ptr::null_mut::<window_pane>());
    events_fire_window(b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char, w);
    server_redraw_window(w);
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe extern "C" fn cmd_resize_pane_mouse_update(
    _self_0: *mut cmd,
    mut item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut event: *mut key_event = cmdq_get_event(item);
    let mut wp: *mut window_pane = (*target).wp;
    let mut wl: *mut winlink = (*target).wl;
    let mut w: *mut window = (*wl).window;
    let mut c: *mut client = cmdq_get_client(item);
    let mut s: *mut session = (*target).s;
    if !(*event)
        .m
        .valid
    {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    wp = cmd_mouse_pane(&raw mut (*event).m, &raw mut s, ::core::ptr::null_mut::<*mut winlink>());
    if wp.is_null() || c.is_null() || (*c).session != s {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if window_pane_is_floating(wp) == 0 {
        (*c).tty
            .mouse_drag_update =
            Some(cmd_resize_pane_mouse_resize_tiled as unsafe extern "C" fn(*mut client, *mut MouseEvent) -> ())
                as Option<unsafe extern "C" fn(*mut client, *mut MouseEvent) -> ()>;
        cmd_resize_pane_mouse_resize_tiled(c, &raw mut (*event).m);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    window_redraw_active_switch(w, wp);
    window_set_active_pane(w, wp, 1 as ::core::ffi::c_int);
    (*c).tty
        .mouse_drag_update = Some(
        cmd_resize_pane_mouse_resize_move_floating as unsafe extern "C" fn(*mut client, *mut MouseEvent) -> (),
    ) as Option<unsafe extern "C" fn(*mut client, *mut MouseEvent) -> ()>;
    cmd_resize_pane_mouse_resize_move_floating(c, &raw mut (*event).m);
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe extern "C" fn cmd_resize_pane_mouse_resize_move_floating(mut c: *mut client, mut m: *mut MouseEvent) {
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut lc: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut y: ::core::ffi::c_int = 0;
    let mut ly: ::core::ffi::c_int = 0;
    let mut x: ::core::ffi::c_int = 0;
    let mut lx: ::core::ffi::c_int = 0;
    let mut sx: ::core::ffi::c_int = 0;
    let mut sy: ::core::ffi::c_int = 0;
    let mut new_sx: ::core::ffi::c_int = 0;
    let mut new_sy: ::core::ffi::c_int = 0;
    let mut left: ::core::ffi::c_int = 0;
    let mut right: ::core::ffi::c_int = 0;
    let mut new_xoff: ::core::ffi::c_int = 0;
    let mut new_yoff: ::core::ffi::c_int = 0;
    let mut resizes: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    wp = cmd_mouse_pane(m, ::core::ptr::null_mut::<*mut session>(), &raw mut wl);
    if wp.is_null() {
        (*c).tty
            .mouse_drag_update = None;
        return;
    }
    w = (*wl).window;
    lc = (*wp).layout_cell as *mut layout_cell;
    sx = (*wp).sx as ::core::ffi::c_int;
    sy = (*wp).sy as ::core::ffi::c_int;
    left = (*wp).xoff - 1 as ::core::ffi::c_int;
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
    y = (*m)
        .y
        .wrapping_add((*m).offset_y) as ::core::ffi::c_int;
    x = (*m)
        .x
        .wrapping_add((*m).offset_x) as ::core::ffi::c_int;
    if (*m).status_at == 0 as ::core::ffi::c_int && y >= (*m).status_lines as ::core::ffi::c_int {
        y = (y as u_int).wrapping_sub((*m).status_lines) as ::core::ffi::c_int;
    } else if (*m).status_at > 0 as ::core::ffi::c_int && y >= (*m).status_at {
        y = (*m).status_at - 1 as ::core::ffi::c_int;
    }
    ly = (*m)
        .last_y
        .wrapping_add((*m).offset_y) as ::core::ffi::c_int;
    lx = (*m)
        .last_x
        .wrapping_add((*m).offset_x) as ::core::ffi::c_int;
    if (*m).status_at == 0 as ::core::ffi::c_int && ly >= (*m).status_lines as ::core::ffi::c_int {
        ly = (ly as u_int).wrapping_sub((*m).status_lines) as ::core::ffi::c_int;
    } else if (*m).status_at > 0 as ::core::ffi::c_int && ly >= (*m).status_at {
        ly = (*m).status_at - 1 as ::core::ffi::c_int;
    }
    if (lx == left || lx == left + 1 as ::core::ffi::c_int) && ly == (*wp).yoff - 1 as ::core::ffi::c_int {
        new_sx = (*lc)
            .g
            .sx
            .wrapping_add((lx - x) as u_int) as ::core::ffi::c_int;
        if new_sx < PANE_MINIMUM {
            new_sx = PANE_MINIMUM;
        }
        new_sy = (*lc)
            .g
            .sy
            .wrapping_add((ly - y) as u_int) as ::core::ffi::c_int;
        if new_sy < PANE_MINIMUM {
            new_sy = PANE_MINIMUM;
        }
        new_xoff = x + 1 as ::core::ffi::c_int;
        new_yoff = y + 1 as ::core::ffi::c_int;
        layout_set_size(lc, new_sx as u_int, new_sy as u_int, new_xoff, new_yoff);
        resizes += 1;
    } else if (lx == right + 1 as ::core::ffi::c_int || lx == right)
        && ly == (*wp).yoff - 1 as ::core::ffi::c_int
    {
        new_sx = x
            - (*lc)
                .g
                .xoff;
        if new_sx < PANE_MINIMUM {
            new_sx = PANE_MINIMUM;
        }
        new_sy = (*lc)
            .g
            .sy
            .wrapping_add((ly - y) as u_int) as ::core::ffi::c_int;
        if new_sy < PANE_MINIMUM {
            new_sy = PANE_MINIMUM;
        }
        new_yoff = y + 1 as ::core::ffi::c_int;
        layout_set_size(
            lc,
            new_sx as u_int,
            new_sy as u_int,
            (*lc)
                .g
                .xoff,
            new_yoff,
        );
        resizes += 1;
    } else if (lx == left || lx == left + 1 as ::core::ffi::c_int) && ly == (*wp).yoff + sy {
        new_sx = (*lc)
            .g
            .sx
            .wrapping_add((lx - x) as u_int) as ::core::ffi::c_int;
        if new_sx < PANE_MINIMUM {
            new_sx = PANE_MINIMUM;
        }
        new_sy = y
            - (*lc)
                .g
                .yoff;
        if new_sy < PANE_MINIMUM {
            return;
        }
        new_xoff = x + 1 as ::core::ffi::c_int;
        layout_set_size(
            lc,
            new_sx as u_int,
            new_sy as u_int,
            new_xoff,
            (*lc)
                .g
                .yoff,
        );
        resizes += 1;
    } else if (lx == right + 1 as ::core::ffi::c_int || lx == right) && ly == (*wp).yoff + sy {
        new_sx = x
            - (*lc)
                .g
                .xoff;
        if new_sx < PANE_MINIMUM {
            new_sx = PANE_MINIMUM;
        }
        new_sy = y
            - (*lc)
                .g
                .yoff;
        if new_sy < PANE_MINIMUM {
            new_sy = PANE_MINIMUM;
        }
        layout_set_size(
            lc,
            new_sx as u_int,
            new_sy as u_int,
            (*lc)
                .g
                .xoff,
            (*lc)
                .g
                .yoff,
        );
        resizes += 1;
    } else if lx == right {
        new_sx = x
            - (*lc)
                .g
                .xoff;
        if new_sx < PANE_MINIMUM {
            return;
        }
        layout_set_size(
            lc,
            new_sx as u_int,
            (*lc)
                .g
                .sy,
            (*lc)
                .g
                .xoff,
            (*lc)
                .g
                .yoff,
        );
        resizes += 1;
    } else if lx == left {
        new_sx = (*lc)
            .g
            .sx
            .wrapping_add((lx - x) as u_int) as ::core::ffi::c_int;
        if new_sx < PANE_MINIMUM {
            return;
        }
        new_xoff = x + 1 as ::core::ffi::c_int;
        layout_set_size(
            lc,
            new_sx as u_int,
            (*lc)
                .g
                .sy,
            new_xoff,
            (*lc)
                .g
                .yoff,
        );
        resizes += 1;
    } else if ly == (*wp).yoff + sy {
        new_sy = y
            - (*lc)
                .g
                .yoff;
        if new_sy < PANE_MINIMUM {
            return;
        }
        layout_set_size(
            lc,
            (*lc)
                .g
                .sx,
            new_sy as u_int,
            (*lc)
                .g
                .xoff,
            (*lc)
                .g
                .yoff,
        );
        resizes += 1;
    } else if ly == (*wp).yoff - 1 as ::core::ffi::c_int {
        new_xoff = (*lc)
            .g
            .xoff
            + (x - lx);
        new_yoff = y + 1 as ::core::ffi::c_int;
        layout_set_size(
            lc,
            (*lc)
                .g
                .sx,
            (*lc)
                .g
                .sy,
            new_xoff,
            new_yoff,
        );
        resizes += 1;
    }
    if resizes != 0 as ::core::ffi::c_int {
        layout_fix_panes(w, ::core::ptr::null_mut::<window_pane>());
        server_redraw_window(w);
        server_redraw_window_borders(w);
    }
}
unsafe extern "C" fn cmd_resize_pane_mouse_resize_tiled(mut c: *mut client, mut m: *mut MouseEvent) {
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut y: u_int = 0;
    let mut ly: u_int = 0;
    let mut x: u_int = 0;
    let mut lx: u_int = 0;
    static mut offsets: [[::core::ffi::c_int; 2]; 5] = [
        [0 as ::core::ffi::c_int, 0 as ::core::ffi::c_int],
        [0 as ::core::ffi::c_int, 1 as ::core::ffi::c_int],
        [1 as ::core::ffi::c_int, 0 as ::core::ffi::c_int],
        [0 as ::core::ffi::c_int, -1 as ::core::ffi::c_int],
        [-1 as ::core::ffi::c_int, 0 as ::core::ffi::c_int],
    ];
    let mut cells: [*mut layout_cell; 5] = [::core::ptr::null_mut::<layout_cell>(); 5];
    let mut lc: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut ncells: u_int = 0 as u_int;
    let mut i: u_int = 0;
    let mut j: u_int = 0;
    let mut resizes: u_int = 0 as u_int;
    let mut r#type: layout_type = layout_type::LAYOUT_LEFTRIGHT;
    wl = cmd_mouse_window(m, ::core::ptr::null_mut::<*mut session>());
    if wl.is_null() {
        (*c).tty
            .mouse_drag_update = None;
        return;
    }
    w = (*wl).window;
    y = (*m)
        .y
        .wrapping_add((*m).offset_y);
    x = (*m)
        .x
        .wrapping_add((*m).offset_x);
    if (*m).status_at == 0 as ::core::ffi::c_int && y >= (*m).status_lines {
        y = y.wrapping_sub((*m).status_lines);
    } else if (*m).status_at > 0 as ::core::ffi::c_int && y >= (*m).status_at as u_int {
        y = ((*m).status_at - 1 as ::core::ffi::c_int) as u_int;
    }
    ly = (*m)
        .last_y
        .wrapping_add((*m).offset_y);
    lx = (*m)
        .last_x
        .wrapping_add((*m).offset_x);
    if (*m).status_at == 0 as ::core::ffi::c_int && ly >= (*m).status_lines {
        ly = ly.wrapping_sub((*m).status_lines);
    } else if (*m).status_at > 0 as ::core::ffi::c_int && ly >= (*m).status_at as u_int {
        ly = ((*m).status_at - 1 as ::core::ffi::c_int) as u_int;
    }
    i = 0 as u_int;
    while (i as usize)
        < ::core::mem::size_of::<[*mut layout_cell; 5]>()
            .wrapping_div(::core::mem::size_of::<*mut layout_cell>())
    {
        lc = layout_search_by_border(
            (*w).layout_root,
            lx.wrapping_add(offsets[i as usize][0usize] as u_int),
            ly.wrapping_add(offsets[i as usize][1usize] as u_int),
        );
        if !lc.is_null() {
            j = 0 as u_int;
            while j < ncells {
                if cells[j as usize] == lc {
                    lc = ::core::ptr::null_mut::<layout_cell>();
                    break;
                } else {
                    j = j.wrapping_add(1);
                }
            }
            if !lc.is_null() {
                cells[ncells as usize] = lc;
                ncells = ncells.wrapping_add(1);
            }
        }
        i = i.wrapping_add(1);
    }
    if ncells == 0 as u_int {
        return;
    }
    i = 0 as u_int;
    while i < ncells {
        r#type = (*(*cells[i as usize]).parent).r#type;
        if y != ly && r#type.0 == layout_type::LAYOUT_TOPBOTTOM.0 {
            layout_resize_layout(
                w,
                cells[i as usize],
                r#type,
                y.wrapping_sub(ly) as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
            );
            resizes = resizes.wrapping_add(1);
        } else if x != lx && r#type.0 == layout_type::LAYOUT_LEFTRIGHT.0 {
            layout_resize_layout(
                w,
                cells[i as usize],
                r#type,
                x.wrapping_sub(lx) as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
            );
            resizes = resizes.wrapping_add(1);
        }
        i = i.wrapping_add(1);
    }
    if resizes != 0 as u_int {
        server_redraw_window(w);
    }
}
