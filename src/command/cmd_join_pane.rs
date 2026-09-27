use crate::app::core::CoreHandle;
use crate::app::server_client::server_client_remove_pane;
pub use crate::app::server_client::{client, key_event};
use crate::app::server_fn::{
    server_kill_window, server_redraw_session, server_redraw_window, server_redraw_window_borders,
    server_status_session, server_unzoom_window,
};
use crate::command::arguments::{args_percentage_and_expand, parse_number};
use crate::command::cmd_find::cmd_find_from_session;
pub use crate::command::cmd_find::cmd_find_state;
use crate::events::events_fire_window;
use crate::mux::layout::{
    layout_assign_pane, layout_close_pane, layout_fix_offsets, layout_fix_panes, layout_get_tiled_cell,
    layout_insert_tile,
};
use crate::mux::resize::recalculate_sizes;
use crate::mux::session::session_select;
use crate::mux::window::{
    window_count_panes, window_fire_pane_moved, window_lost_pane, window_pane_get_pane_lines,
    window_pane_is_floating, window_redraw_active_switch, window_set_active_pane,
};
use crate::terminal::tty_keys::MouseEvent;
use crate::ui::screen_redraw::redraw_invalidate_scene;
use std::ptr;

use crate::command::arguments::Args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command, cmd_mouse_pane};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{
    cmdq_error_fmt, cmdq_get_client, cmdq_get_current, cmdq_get_event, cmdq_get_source, cmdq_get_target,
};
pub use crate::mux::session::session;

pub use crate::mux::window::{pane_lines, window, window_pane, winlink};

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

use crate::platform::libc_bindings::free;
pub const WINDOW_ZOOMED: i32 = 0x8 as i32;
pub const LAYOUT_CELL_FLOATING: i32 = 0x1 as i32;
pub const SPAWN_BEFORE: i32 = 0x8 as i32;
pub const SPAWN_FULLSIZE: i32 = 0x20 as i32;
pub const SPAWN_HORIZONTAL: i32 = 0x200 as i32;
use crate::command::cmd::CmdEntryFlags;
pub static cmd_join_pane_entry: cmd_entry = cmd_entry {
    name: c"join-pane",
    alias: Some(c"joinp"),
    args: args_parse {
        template: c"bdfhvp:l:s:t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-bdfhv] [-l size] [-s src-pane] [-t dst-pane]",
    source: cmd_entry_flag {
        flag: Some(b's'),
        r#type: TargetKind::Pane,
        flags: FindFlags::DEFAULT_MARKED,
    },
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_join_pane_exec,
};
pub static cmd_move_pane_entry: cmd_entry = cmd_entry {
    name: c"move-pane",
    alias: Some(c"movep"),
    args: args_parse {
        template: c"bdD::fhMvl:L::P:R::s:t:U::X:Y:z:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-bdfhMv] [-D lines] [-l size] [-L columns] [-P position] [-R columns] [-s src-pane] [-t dst-pane] [-U lines] [-X x-position] [-Y y-position] [-z z-index]",
    source: cmd_entry_flag {
        flag: Some(b's'),
        r#type: TargetKind::Pane,
        flags: FindFlags::DEFAULT_MARKED,
    },
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_join_pane_exec,
};
unsafe fn cmd_join_pane_place(
    mut item: *mut cmdq_item,
    mut wl: *mut winlink,
    mut wp: *mut window_pane,
    position: &[u8],
) -> CmdResult {
    let mut w: *mut window = {
        let winlink = &*wl;
        winlink.window()
    };
    let cell = (*wp)
        .layout_cell()
        .expect("pane must have a layout cell");
    let mut owp: *mut window_pane = ptr::null_mut();
    let mut wx: i32 = (*w).sx as i32;
    let mut wy: i32 = (*w).sy as i32;
    let geometry = (*w)
        .layout
        .geometry(cell);
    let mut px: i32 = geometry.sx as i32;
    let mut py: i32 = geometry.sy as i32;
    let mut xoff: i32 = geometry.xoff;
    let mut yoff: i32 = geometry.yoff;
    let mut border: i32 = 1 as i32;
    if window_pane_get_pane_lines(wp).0 == pane_lines::PANE_LINES_NONE.0 {
        border = 0 as i32;
    }
    if position == b"top-left" {
        xoff = border;
        yoff = border;
    } else if position == b"top-centre" || position == b"top-center" {
        xoff = (wx - px) / 2 as i32;
        yoff = border;
    } else if position == b"top-right" {
        xoff = wx - px - border;
        yoff = border;
    } else if position == b"centre-left" || position == b"center-left" {
        xoff = border;
        yoff = (wy - py) / 2 as i32;
    } else if position == b"centre" || position == b"center" {
        xoff = (wx - px) / 2 as i32;
        yoff = (wy - py) / 2 as i32;
    } else if position == b"centre-right" || position == b"center-right" {
        xoff = wx - px - border;
        yoff = (wy - py) / 2 as i32;
    } else if position == b"bottom-left" {
        xoff = border;
        yoff = wy - py - border;
    } else if position == b"bottom-centre" || position == b"bottom-center" {
        xoff = (wx - px) / 2 as i32;
        yoff = wy - py - border;
    } else if position == b"bottom-right" {
        xoff = wx - px - border;
        yoff = wy - py - border;
    } else if position == b"top-left-centre" || position == b"top-left-center" {
        xoff = wx / 4 as i32 - px / 2 as i32;
        yoff = wy / 4 as i32 - py / 2 as i32;
    } else if position == b"top-right-centre" || position == b"top-right-center" {
        xoff = 3 as i32 * wx / 4 as i32 - px / 2 as i32;
        yoff = wy / 4 as i32 - py / 2 as i32;
    } else if position == b"bottom-left-centre" || position == b"bottom-left-center" {
        xoff = wx / 4 as i32 - px / 2 as i32;
        yoff = 3 as i32 * wy / 4 as i32 - py / 2 as i32;
    } else if position == b"bottom-right-centre" || position == b"bottom-right-center" {
        xoff = 3 as i32 * wx / 4 as i32 - px / 2 as i32;
        yoff = 3 as i32 * wy / 4 as i32 - py / 2 as i32;
    } else if position == b"front" {
        crate::mux::window::window_pane_z_move(w, wp, 0);
    } else if position == b"back" {
        crate::mux::window::window_pane_z_back(w, wp);
    } else if position == b"forward" {
        owp = crate::mux::window::window_pane_zprevious(w, wp);
        if !owp.is_null() {
            let key = (*owp).model_key();
            let index = (*w)
                .z_order
                .iter()
                .position(|entry| *entry == key)
                .expect("previous pane missing");
            crate::mux::window::window_pane_z_move(w, wp, index);
        }
    } else if position == b"backward" {
        owp = crate::mux::window::window_pane_znext(w, wp);
        if !owp.is_null() && window_pane_is_floating(owp) != 0 {
            let key = (*owp).model_key();
            let index = (*w)
                .z_order
                .iter()
                .position(|entry| *entry == key)
                .expect("next pane missing");
            crate::mux::window::window_pane_z_move(w, wp, index);
        }
    } else if position == b"forward-loop" {
        owp = crate::mux::window::window_pane_zprevious(w, wp);
        if !owp.is_null() {
            let key = (*owp).model_key();
            let index = (*w)
                .z_order
                .iter()
                .position(|entry| *entry == key)
                .expect("previous pane missing");
            crate::mux::window::window_pane_z_move(w, wp, index);
        } else {
            crate::mux::window::window_pane_z_back(w, wp);
        }
    } else if position == b"backward-loop" {
        owp = crate::mux::window::window_pane_znext(w, wp);
        if !owp.is_null() && window_pane_is_floating(owp) != 0 {
            let key = (*owp).model_key();
            let index = (*w)
                .z_order
                .iter()
                .position(|entry| *entry == key)
                .expect("next pane missing");
            crate::mux::window::window_pane_z_move(w, wp, index);
        } else {
            crate::mux::window::window_pane_z_move(w, wp, 0);
        }
    } else {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"unknown position: ");
            message.bytes(position);
        });
        return Err(CmdError);
    }
    if xoff != geometry.xoff || yoff != geometry.yoff {
        (*w).layout
            .set_xoff(cell, xoff);
        (*w).layout
            .set_yoff(cell, yoff);
        layout_fix_panes(&mut *w, None);
    }
    redraw_invalidate_scene(w);
    events_fire_window(b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char, w);
    server_redraw_window(w);
    Ok(CmdFlow::Normal)
}
unsafe fn cmd_join_pane_move(
    core: CoreHandle,
    mut item: *mut cmdq_item,
    mut args: *mut Args,
    mut wl: *mut winlink,
    mut wp: *mut window_pane,
) -> CmdResult {
    // SAFETY: command arguments outlive this handler and are only read here.
    let arguments = &*args;
    let mut w: *mut window = {
        let winlink = &*wl;
        winlink.window()
    };
    let cell = (*wp)
        .layout_cell()
        .expect("pane must have a layout cell");
    let mut cause: *mut ::core::ffi::c_char = ptr::null_mut();
    let geometry = (*w)
        .layout
        .geometry(cell);
    let mut xoff: i32 = geometry.xoff;
    let mut yoff: i32 = geometry.yoff;
    let mut adjust: i32 = 0;
    let mut lines: pane_lines = window_pane_get_pane_lines(wp);
    if arguments.flag_count(b'X') != 0 {
        xoff = args_percentage_and_expand(
            core,
            args,
            'X' as u8,
            -((*w).sx as i32) as i64,
            (*w).sx as i64,
            (*w).sx as i64,
            item,
            &raw mut cause,
        ) as i32;
        if !cause.is_null() {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"position ");
                message.c_str(cause);
            });
            free(cause as *mut ::core::ffi::c_void);
            return Err(CmdError);
        }
        if lines.0 != pane_lines::PANE_LINES_NONE.0 {
            xoff += 1 as i32;
        }
    }
    if arguments.flag_count(b'Y') != 0 {
        yoff = args_percentage_and_expand(
            core,
            args,
            b'Y',
            -((*w).sy as i32) as i64,
            (*w).sy as i64,
            (*w).sy as i64,
            item,
            &raw mut cause,
        ) as i32;
        if !cause.is_null() {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"position ");
                message.c_str(cause);
            });
            free(cause as *mut ::core::ffi::c_void);
            return Err(CmdError);
        }
        if lines.0 != pane_lines::PANE_LINES_NONE.0 {
            yoff += 1 as i32;
        }
    }
    for flag in [b'U', b'D', b'L', b'R'] {
        if arguments.flag_count(flag) == 0 {
            continue;
        }
        let value = arguments
            .get(flag)
            .map_or(&b"1"[..], AsRef::as_ref);
        adjust = match parse_number(value, i32::MIN.into(), i32::MAX.into()) {
            Ok(adjustment) => adjustment as i32,
            Err(error) => {
                cmdq_error_fmt(item, |message| {
                    message.bytes(b"offset ");
                    message.bytes(error);
                });
                return Err(CmdError);
            }
        };
        if flag == b'U' {
            yoff -= adjust;
        } else if flag == b'D' {
            yoff += adjust;
        } else if flag == b'L' {
            xoff -= adjust;
        } else {
            xoff += adjust;
        }
    }
    if xoff != geometry.xoff || yoff != geometry.yoff {
        (*w).layout
            .set_xoff(cell, xoff);
        (*w).layout
            .set_yoff(cell, yoff);
        layout_fix_panes(&mut *w, None);
        events_fire_window(b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char, w);
        server_redraw_window(w);
    }
    Ok(CmdFlow::Normal)
}
unsafe fn cmd_join_pane_mouse_update(item: *mut cmdq_item) -> CmdResult {
    let target = cmdq_get_target(item);
    let mut event: *mut key_event = cmdq_get_event(item);
    let mut c: *mut client = cmdq_get_client(item);
    let mut s: *mut session = target.session();
    let mut wl: *mut winlink = ptr::null_mut();
    let mut w: *mut window = ptr::null_mut();
    let mut wp: *mut window_pane = ptr::null_mut();
    if !(*event)
        .m
        .valid
    {
        return Ok(CmdFlow::Normal);
    }
    wp = cmd_mouse_pane(&raw mut (*event).m, &raw mut s, &raw mut wl);
    if wp.is_null() || c.is_null() || (*c).session != s {
        return Ok(CmdFlow::Normal);
    }
    if window_pane_is_floating(wp) == 0 {
        return Ok(CmdFlow::Normal);
    }
    let winlink = &*wl;
    w = winlink.window();
    window_redraw_active_switch(w, wp);
    window_set_active_pane(w, wp, 1 as i32);
    (*c).tty
        .mouse_drag_update = Some(cmd_join_pane_mouse_move);
    cmd_join_pane_mouse_move(c, &raw mut (*event).m);
    Ok(CmdFlow::Normal)
}
unsafe fn cmd_join_pane_mouse_move(mut c: *mut client, mut m: *mut MouseEvent) {
    let mut wl: *mut winlink = ptr::null_mut();
    let wp = cmd_mouse_pane(m, ptr::null_mut(), &raw mut wl);
    if wp.is_null() {
        (*c).tty
            .mouse_drag_update = None;
        return;
    }
    let winlink = &*wl;
    let w = winlink.window();
    let cell = (*wp)
        .layout_cell()
        .expect("pane must have a layout cell");
    // Terminal mouse coordinates can span u32; C adds the viewport offset before casting to int.
    let mut y = (*m)
        .y
        .wrapping_add((*m).offset_y) as i32;
    let x = (*m)
        .x
        .wrapping_add((*m).offset_x) as i32;
    if (*m).status_at == 0 as i32 && y >= (*m).status_lines as i32 {
        y -= (*m).status_lines as i32;
    } else if (*m).status_at > 0 as i32 && y >= (*m).status_at {
        y = (*m).status_at - 1 as i32;
    }
    let mut ly = (*m)
        .last_y
        .wrapping_add((*m).offset_y) as i32;
    let lx = (*m)
        .last_x
        .wrapping_add((*m).offset_x) as i32;
    if (*m).status_at == 0 as i32 && ly >= (*m).status_lines as i32 {
        ly -= (*m).status_lines as i32;
    } else if (*m).status_at > 0 as i32 && ly >= (*m).status_at {
        ly = (*m).status_at - 1 as i32;
    }
    if x != lx || y != ly {
        let geometry = (*w)
            .layout
            .geometry(cell);
        (*w).layout
            .set_xoff(cell, geometry.xoff + (x - lx));
        (*w).layout
            .set_yoff(cell, geometry.yoff + (y - ly));
        layout_fix_panes(&mut *w, None);
        server_redraw_window(w);
        server_redraw_window_borders(w);
    }
}
unsafe fn cmd_join_pane_zindex(
    mut item: *mut cmdq_item,
    mut wl: *mut winlink,
    mut wp: *mut window_pane,
    value: &[u8],
) -> CmdResult {
    let mut w: *mut window = {
        let winlink = &*wl;
        winlink.window()
    };
    let mut owp: *mut window_pane = ptr::null_mut();
    let mut n: u32 = 0;
    let z = match parse_number(value, 0, u32::MAX.into()) {
        Ok(index) => index as u32,
        Err(error) => {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"z-index ");
                message.bytes(error);
            });
            return Err(CmdError);
        }
    };
    n = 0;
    owp = crate::mux::window::window_pane_zfirst(w);
    while !owp.is_null() && n < z {
        if owp != wp {
            if window_pane_is_floating(owp) == 0 {
                break;
            }
            n += 1;
        }
        owp = crate::mux::window::window_pane_znext(w, owp);
    }
    crate::mux::window::window_pane_z_move(w, wp, n as usize);
    redraw_invalidate_scene(w);
    events_fire_window(b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char, w);
    server_redraw_window(w);
    Ok(CmdFlow::Normal)
}
unsafe fn cmd_join_pane_tile(
    mut item: *mut cmdq_item,
    mut args: *mut Args,
    mut w: *mut window,
    mut wp: *mut window_pane,
) -> CmdResult {
    let cell = (*wp)
        .layout_cell()
        .expect("pane must have a layout cell");
    if window_pane_is_floating(wp) == 0 {
        cmdq_error_fmt(item, |message| message.bytes(b"pane is not floating"));
        return Err(CmdError);
    }
    if (*w).flags & WINDOW_ZOOMED != 0 {
        cmdq_error_fmt(item, |message| message.bytes(b"can't tile a pane while window is zoomed"));
        return Err(CmdError);
    }
    let geometry = (*w)
        .layout
        .geometry(cell);
    (*w).layout
        .set_floating_geometry(cell, geometry);
    if layout_insert_tile(&mut *w, cell) != 0 as i32 {
        cmdq_error_fmt(item, |message| message.bytes(b"no space for a new pane"));
        return Err(CmdError);
    }
    (*w).layout
        .set_floating(cell, false);
    let back = (*w)
        .z_order
        .len()
        - 1;
    crate::mux::window::window_pane_z_move(w, wp, back);
    // SAFETY: command arguments outlive this handler and are only read here.
    let arguments = &*args;
    if arguments.flag_count(b'd') == 0 {
        window_set_active_pane(w, wp, 1 as i32);
    }
    layout_fix_offsets(&mut *w);
    layout_fix_panes(&mut *w, None);
    redraw_invalidate_scene(w);
    events_fire_window(b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char, w);
    server_redraw_window(w);
    Ok(CmdFlow::Normal)
}
unsafe fn cmd_join_pane_exec(
    command: &Command,
    item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let args: *mut Args = crate::command::cmd::cmd_get_args((command as *const Command).cast_mut());
    // SAFETY: command arguments outlive this handler and are only read here.
    let arguments = &*args;
    let mut current: *mut cmd_find_state = cmdq_get_current(item);
    let target = cmdq_get_target(item);
    let source = cmdq_get_source(item);
    let mut dst_s: *mut session = ptr::null_mut();
    let mut src_wl: *mut winlink = ptr::null_mut();
    let mut dst_wl: *mut winlink = ptr::null_mut();
    let mut src_w: *mut window = ptr::null_mut();
    let mut dst_w: *mut window = ptr::null_mut();
    let mut src_wp: *mut window_pane = ptr::null_mut();
    let mut dst_wp: *mut window_pane = ptr::null_mut();
    let mut cause: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut flags: i32 = 0 as i32;
    let mut dst_idx: i32 = 0;
    let mut layout_cell = None;
    dst_s = target.session();
    dst_wl = target.winlink();
    dst_wp = target.pane();
    let destination_winlink = &*dst_wl;
    dst_w = destination_winlink.window();
    dst_idx = (*dst_wl).idx;
    if ptr::eq(command.entry(), &cmd_move_pane_entry) {
        if arguments.flag_count(b'M') != 0 {
            return cmd_join_pane_mouse_update(item);
        }
        if arguments.flag_count(b'P') != 0
            || arguments.flag_count(b'z') != 0
            || arguments.flag_count(b'X') != 0
            || arguments.flag_count(b'Y') != 0
            || arguments.flag_count(b'U') != 0
            || arguments.flag_count(b'D') != 0
            || arguments.flag_count(b'L') != 0
            || arguments.flag_count(b'R') != 0
        {
            if window_pane_is_floating(dst_wp) == 0 {
                cmdq_error_fmt(item, |message| message.bytes(b"pane is not floating"));
                return Err(CmdError);
            }
            server_unzoom_window(dst_w);
            if let Some(position) = arguments.get(b'P') {
                return cmd_join_pane_place(item, dst_wl, dst_wp, position);
            }
            if let Some(index) = arguments.get(b'z') {
                return cmd_join_pane_zindex(item, dst_wl, dst_wp, index);
            }
            return cmd_join_pane_move(io.core_handle(), item, args, dst_wl, dst_wp);
        }
    }
    src_wl = source.winlink();
    src_wp = source.pane();
    let source_winlink = &*src_wl;
    src_w = source_winlink.window();
    let source_modal = {
        let source_window = &*src_w;
        source_window.modal()
    };
    let destination_modal = {
        let destination_window = &*dst_w;
        destination_window.modal()
    };
    if src_wp == source_modal || dst_wp == destination_modal {
        cmdq_error_fmt(item, |message| message.bytes(b"pane is modal"));
        return Err(CmdError);
    }
    server_unzoom_window(dst_w);
    server_unzoom_window(src_w);
    if src_wp == dst_wp {
        if window_pane_is_floating(src_wp) != 0 {
            return cmd_join_pane_tile(item, args, src_w, src_wp);
        }
        cmdq_error_fmt(item, |message| message.bytes(b"source and target panes must be different"));
        return Err(CmdError);
    }
    if arguments.flag_count(b'h') != 0 {
        flags |= SPAWN_HORIZONTAL;
    }
    if arguments.flag_count(b'b') != 0 {
        flags |= SPAWN_BEFORE;
    }
    if arguments.flag_count(b'f') != 0 {
        flags |= SPAWN_FULLSIZE;
    }
    layout_cell = layout_get_tiled_cell(item, args, dst_w, dst_wp, flags, &raw mut cause);
    if !cause.is_null() {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"size or position ");
            message.c_str(cause);
        });
        free(cause as *mut ::core::ffi::c_void);
        return Err(CmdError);
    }
    layout_close_pane(src_wp);
    server_client_remove_pane(src_wp);
    let previous = crate::mux::window::window_pane_previous(src_w, src_wp);
    let next = crate::mux::window::window_pane_next(src_w, src_wp);
    window_lost_pane(src_w, src_wp, previous, next);
    let source_key = (*src_wp).model_key();
    (*src_w)
        .panes
        .retain(|pane| *pane != source_key);
    (*src_w)
        .z_order
        .retain(|pane| *pane != source_key);
    (*src_wp).set_window(&*dst_w);
    (*src_wp)
        .flags
        .insert(crate::mux::window::PaneFlags::STYLECHANGED | crate::mux::window::PaneFlags::THEMECHANGED);
    let target_key = (*dst_wp).model_key();
    let pane_index = (*dst_w)
        .panes
        .iter()
        .position(|key| *key == target_key)
        .expect("target pane missing");
    let z_index = (*dst_w)
        .z_order
        .iter()
        .position(|key| *key == target_key)
        .expect("target z entry missing");
    if flags & SPAWN_BEFORE != 0 {
        (*dst_w)
            .panes
            .insert(pane_index, source_key);
        (*dst_w)
            .z_order
            .insert(z_index, source_key);
    } else {
        (*dst_w)
            .panes
            .insert(pane_index + 1, source_key);
        (*dst_w)
            .z_order
            .insert(z_index + 1, source_key);
    }
    layout_assign_pane(&mut *dst_w, layout_cell.expect("layout cell key"), &mut *src_wp, false);
    (*src_wp)
        .palette
        .update_from_options((*src_wp).options);
    recalculate_sizes();
    server_redraw_window(src_w);
    server_redraw_window(dst_w);
    if arguments.flag_count(b'd') == 0 {
        window_set_active_pane(dst_w, src_wp, 1 as i32);
        session_select(dst_s, dst_idx);
        cmd_find_from_session(&mut *current, dst_s, FindFlags::empty());
        server_redraw_session(dst_s);
    } else {
        server_status_session(dst_s);
    }
    window_fire_pane_moved(src_wp, src_w, (*src_wl).idx, dst_w, dst_idx);
    if window_count_panes(src_w, 1 as i32) == 0 as u32 {
        server_kill_window(src_w, 1 as i32);
    } else {
        events_fire_window(b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char, src_w);
    }
    events_fire_window(b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char, dst_w);
    Ok(CmdFlow::Normal)
}
