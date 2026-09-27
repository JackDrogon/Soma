pub use crate::app::server_client::client;
use crate::app::server_client::server_client_remove_pane;
use crate::app::server_fn::{
    server_link_window, server_redraw_session, server_redraw_window, server_status_session_group,
    server_unlink_window, server_unzoom_window,
};
use crate::app::tmux::{check_name, clean_name};
use crate::command::arguments::Args;
use crate::command::arguments::{args_get, args_has};
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd_find::cmd_find_from_session;
pub use crate::command::cmd_find::cmd_find_state;
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{
    cmdq_error_fmt, cmdq_get_current, cmdq_get_source, cmdq_get_target, cmdq_get_target_client, cmdq_print_c_str,
};
use crate::config::options::{options_get_number, options_set_number};
use crate::events::events_fire_window;
use crate::format::format_single;
use crate::mux::layout::{
    layout_close_pane, layout_fix_offsets, layout_fix_panes, layout_floating_args_parse, layout_init,
    layout_remove_tile, pane_lines,
};
use crate::mux::names::default_window_name;
pub use crate::mux::session::session;
use crate::mux::session::{session_attach, session_select};
use crate::mux::window::window_create;
pub use crate::mux::window::{window, window_pane, winlink};
use crate::mux::window::{
    window_add_ref, window_count_panes, window_fire_pane_moved, window_get_pane_lines, window_lost_pane,
    window_pane_is_floating, window_remove_ref, window_set_active_pane, window_set_name, winlink_find_by_index,
    winlink_find_by_window, winlink_shuffle_up,
};
use crate::ui::window_border::window_set_fill_cells;
use std::{mem, ptr};

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

use crate::platform::libc_bindings::free;

pub const WINDOW_ZOOMED: i32 = 0x8 as i32;
pub const LAYOUT_CELL_FLOATING: i32 = 0x1 as i32;
pub const BREAK_PANE_TEMPLATE: [::core::ffi::c_char; 46] = unsafe {
    mem::transmute::<[u8; 46], [::core::ffi::c_char; 46]>(*b"#{session_name}:#{window_index}.#{pane_index}\0")
};
use crate::command::cmd::CmdEntryFlags;
pub static cmd_break_pane_entry: cmd_entry = cmd_entry {
    name: c"break-pane",
    alias: Some(c"breakp"),
    args: args_parse {
        template: c"abdPF:n:s:t:Wx:X:y:Y:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-abdPW] [-F format] [-n window-name] [-s src-pane] [-t dst-window] [-x width] [-y height] [-X x-position] [-Y y-position]",
    source: cmd_entry_flag {
        flag: Some(b's'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::WINDOW_INDEX,
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_break_pane_exec,
};
unsafe fn cmd_break_pane_float(
    mut item: *mut cmdq_item,
    mut args: *mut Args,
    mut w: *mut window,
    mut wp: *mut window_pane,
) -> CmdResult {
    let cell = (*wp)
        .layout_cell()
        .expect("pane must have a layout cell");
    let mut cause: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut lines: pane_lines = window_get_pane_lines(w);
    let mut floating_geometry = (*w)
        .layout
        .floating_geometry(cell);
    if window_pane_is_floating(wp) != 0 {
        cmdq_error_fmt(item, |message| message.bytes(b"pane is already floating"));
        return Err(CmdError);
    }
    if (*w).flags & WINDOW_ZOOMED != 0 {
        cmdq_error_fmt(item, |message| message.bytes(b"can't float a pane while window is zoomed"));
        return Err(CmdError);
    }
    if layout_floating_args_parse(item, args, lines, w, &raw mut floating_geometry, &raw mut cause) != 0 as i32 {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"failed to float pane: ");
            message.c_str(cause);
        });
        free(cause as *mut ::core::ffi::c_void);
        return Err(CmdError);
    }
    (*w).layout
        .set_floating_geometry(cell, floating_geometry);
    let window = &mut *w;
    layout_remove_tile(window, cell);
    window
        .layout
        .set_geometry(cell, floating_geometry);
    window
        .layout
        .set_floating(cell, true);
    crate::mux::window::window_pane_z_move(w, wp, 0);
    if args_has(args, b'd') == 0 {
        window_set_active_pane(w, wp, 1 as i32);
    }
    layout_fix_offsets(&mut *w);
    layout_fix_panes(&mut *w, None);
    events_fire_window(b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char, w);
    server_redraw_window(w);
    Ok(CmdFlow::Normal)
}
unsafe fn cmd_break_pane_exec(
    command: &Command,
    item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let args: *mut Args = crate::command::cmd::cmd_get_args((command as *const Command).cast_mut());
    let mut current: *mut cmd_find_state = cmdq_get_current(item);
    let target = cmdq_get_target(item);
    let source = cmdq_get_source(item);
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut wl: *mut winlink = source.winlink();
    let mut src_s: *mut session = source.session();
    let mut dst_s: *mut session = target.session();
    let mut wp: *mut window_pane = source.pane();
    let mut w: *mut window = {
        let winlink = &*wl;
        winlink.window()
    };
    let mut old_w: *mut window = w;
    let mut cause: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut cp: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut idx: i32 = target.index;
    let mut before: i32 = 0;
    let mut old_idx: i32 = (*wl).idx;
    let mut template: *const ::core::ffi::c_char = ptr::null();
    let mut name: *const ::core::ffi::c_char = args_get(args, 'n' as u8);
    let modal = {
        let window = &*w;
        window.modal()
    };
    if wp == modal {
        cmdq_error_fmt(item, |message| message.bytes(b"pane is modal"));
        return Err(CmdError);
    }
    if args_has(args, 'W' as u8) != 0 {
        return cmd_break_pane_float(item, args, w, wp);
    }
    if !name.is_null() && check_name(name) == 0 {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"invalid window name: ");
            message.c_str(name);
        });
        return Err(CmdError);
    }
    before = args_has(args, 'b' as u8);
    if args_has(args, b'a') != 0 || before != 0 {
        if !target
            .winlink()
            .is_null()
        {
            idx = winlink_shuffle_up(dst_s, target.winlink(), before);
        } else {
            let destination_session = &*dst_s;
            idx = winlink_shuffle_up(dst_s, destination_session.current(), before);
        }
        if idx == -1 as i32 {
            return Err(CmdError);
        }
    }
    server_unzoom_window(w);
    if window_count_panes(w, 1 as i32) == 1 as u32 {
        if server_link_window(
            src_s,
            wl,
            dst_s,
            idx,
            0 as i32,
            (args_has(args, b'd') == 0) as i32,
            &raw mut cause,
        ) != 0 as i32
        {
            cmdq_error_fmt(item, |message| message.c_str(cause));
            free(cause as *mut ::core::ffi::c_void);
            return Err(CmdError);
        }
        if !name.is_null() {
            window_set_name(w, name, 0 as i32);
            options_set_number(
                (*w).options,
                b"automatic-rename\0".as_ptr() as *const ::core::ffi::c_char,
                0 as i64,
            );
        }
        server_unlink_window(src_s, wl);
        wl = winlink_find_by_window(&raw mut (*dst_s).windows, w);
        if wl.is_null() {
            return Err(CmdError);
        }
        window_fire_pane_moved(wp, old_w, old_idx, w, (*wl).idx);
    } else {
        if idx != -1 as i32 && !winlink_find_by_index(&raw mut (*dst_s).windows, idx).is_null() {
            cmdq_error_fmt(item, |message| write!(message, "index in use: {idx}"));
            return Err(CmdError);
        }
        let previous = crate::mux::window::window_pane_previous(w, wp);
        let next = crate::mux::window::window_pane_next(w, wp);
        let pane_key = (*wp).model_key();
        (*w).panes
            .retain(|pane| *pane != pane_key);
        (*w).z_order
            .retain(|pane| *pane != pane_key);
        server_client_remove_pane(wp);
        window_lost_pane(w, wp, previous, next);
        layout_close_pane(wp);
        (*wp).set_window(&*window_create(
            (*old_w)
                .model
                .expect("source window must have a model owner"),
            (*w).sx,
            (*w).sy,
            (*w).xpixel,
            (*w).ypixel,
        ));
        let pane = &*wp;
        w = pane.window();
        window_add_ref(w, b"cmd_break_pane_exec\0".as_ptr() as *const ::core::ffi::c_char);
        (*wp)
            .flags
            .insert(crate::mux::window::PaneFlags::STYLECHANGED | crate::mux::window::PaneFlags::THEMECHANGED);
        (*w).panes
            .insert(0, pane_key);
        (*w).z_order
            .insert(0, pane_key);
        (*w).set_active(wp.as_ref());
        (*w).latest = tc as *mut ::core::ffi::c_void;
        free((*w).name as *mut ::core::ffi::c_void);
        if name.is_null() {
            (*w).name = default_window_name(w);
        } else {
            (*w).name = clean_name(name, 0 as i32);
            options_set_number(
                (*w).options,
                b"automatic-rename\0".as_ptr() as *const ::core::ffi::c_char,
                0 as i64,
            );
        }
        window_set_fill_cells(w);
        if idx == -1 as i32 {
            idx = (-1 as i64
                - options_get_number((*dst_s).options, b"base-index\0".as_ptr() as *const ::core::ffi::c_char))
                as i32;
        }
        wl = session_attach(dst_s, w, idx, &raw mut cause);
        layout_init(&mut *w, &mut *wp);
        (*wp)
            .flags
            .insert(crate::mux::window::PaneFlags::CHANGED);
        (*wp)
            .palette
            .update_from_options((*wp).options);
        window_remove_ref(w, b"cmd_break_pane_exec\0".as_ptr() as *const ::core::ffi::c_char);
        events_fire_window(b"window-created\0".as_ptr() as *const ::core::ffi::c_char, w);
        window_fire_pane_moved(wp, old_w, old_idx, w, (*wl).idx);
        if args_has(args, b'd') == 0 {
            session_select(dst_s, (*wl).idx);
            cmd_find_from_session(&mut *current, dst_s, FindFlags::empty());
        }
        server_redraw_session(src_s);
        if src_s != dst_s {
            server_redraw_session(dst_s);
        }
        server_status_session_group(src_s);
        if src_s != dst_s {
            server_status_session_group(dst_s);
        }
    }
    if args_has(args, 'P' as u8) != 0 {
        template = args_get(args, b'F');
        if template.is_null() {
            template = BREAK_PANE_TEMPLATE.as_ptr();
        }
        cp = format_single(io.core_handle(), item, template, tc, dst_s, wl, wp);
        cmdq_print_c_str(item, cp);
        free(cp as *mut ::core::ffi::c_void);
    }
    Ok(CmdFlow::Normal)
}
