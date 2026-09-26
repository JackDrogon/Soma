pub use crate::app::server_client::client;
use crate::app::server_client::server_client_remove_pane;
use crate::app::server_fn::{
    server_link_window, server_redraw_session, server_redraw_window, server_status_session_group,
    server_unlink_window, server_unzoom_window,
};
use crate::app::tmux::{check_name, clean_name};
use crate::command::arguments::Args;
use crate::command::arguments::{args_get, args_has};
use crate::command::cmd::cmd_get_args;
pub use crate::command::cmd::{cmd, cmd_retval};
use crate::command::cmd_find::cmd_find_from_session;
pub use crate::command::cmd_find::cmd_find_state;
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{
    cmdq_error_fmt, cmdq_get_current, cmdq_get_source, cmdq_get_target, cmdq_get_target_client, cmdq_print_c_str,
};
use crate::config::options::{options_get_number, options_set_number, options_set_parent};
use crate::events::events_fire_window;
use crate::format::format_single;
use crate::mux::layout::{
    layout_close_pane, layout_fix_offsets, layout_fix_panes, layout_floating_args_parse, layout_init,
    layout_remove_tile, layout_set_size, pane_lines,
};
use crate::mux::names::default_window_name;
pub use crate::mux::session::session;
use crate::mux::session::{session_attach, session_select};
pub use crate::mux::window::layout_cell;
pub use crate::mux::window::layout_geometry;
use crate::mux::window::window_create;
pub use crate::mux::window::{window, window_pane, winlink};
use crate::mux::window::{
    window_add_ref, window_count_panes, window_fire_pane_moved, window_get_pane_lines, window_lost_pane,
    window_pane_is_floating, window_remove_ref, window_set_active_pane, window_set_name, winlink_find_by_index,
    winlink_find_by_window, winlink_shuffle_up,
};
use crate::ui::window_border::window_set_fill_cells;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

use crate::platform::libc_bindings::free;
pub use crate::platform::libc_bindings::{u_char, u_int};

pub const PANE_CHANGED: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const PANE_STYLECHANGED: ::core::ffi::c_int = 0x1000 as ::core::ffi::c_int;
pub const PANE_THEMECHANGED: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const WINDOW_ZOOMED: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const LAYOUT_CELL_FLOATING: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const BREAK_PANE_TEMPLATE: [::core::ffi::c_char; 46] = unsafe {
    ::core::mem::transmute::<[u8; 46], [::core::ffi::c_char; 46]>(
        *b"#{session_name}:#{window_index}.#{pane_index}\0",
    )
};
use crate::command::cmd::{CmdEntryFlags, legacy_exec};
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
    exec: legacy_exec!(cmd_break_pane_exec),
};
unsafe extern "C" fn cmd_break_pane_float(
    mut item: *mut cmdq_item,
    mut args: *mut Args,
    mut w: *mut window,
    mut wp: *mut window_pane,
) -> cmd_retval {
    let mut lc: *mut layout_cell = (*wp).layout_cell;
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut lines: pane_lines = window_get_pane_lines(w);
    let mut fg: *mut layout_geometry = &raw mut (*lc).fg;
    if window_pane_is_floating(wp) != 0 {
        cmdq_error_fmt(item, |message| message.bytes(b"pane is already floating"));
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if (*w).flags & WINDOW_ZOOMED != 0 {
        cmdq_error_fmt(item, |message| message.bytes(b"can't float a pane while window is zoomed"));
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if layout_floating_args_parse(item, args, lines, w, fg, &raw mut cause) != 0 as ::core::ffi::c_int {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"failed to float pane: ");
            message.c_str(cause);
        });
        free(cause as *mut ::core::ffi::c_void);
        return cmd_retval::CMD_RETURN_ERROR;
    }
    layout_remove_tile(w, lc);
    layout_set_size(lc, (*fg).sx, (*fg).sy, (*fg).xoff, (*fg).yoff);
    (*lc).flags |= LAYOUT_CELL_FLOATING;
    if !(*wp)
        .zentry
        .tqe_next
        .is_null()
    {
        (*(*wp)
            .zentry
            .tqe_next)
            .zentry
            .tqe_prev = (*wp)
            .zentry
            .tqe_prev;
    } else {
        (*w).z_index
            .tqh_last = (*wp)
            .zentry
            .tqe_prev;
    }
    *(*wp)
        .zentry
        .tqe_prev = (*wp)
        .zentry
        .tqe_next;
    (*wp)
        .zentry
        .tqe_next = (*w)
        .z_index
        .tqh_first;
    if !(*wp)
        .zentry
        .tqe_next
        .is_null()
    {
        (*(*w)
            .z_index
            .tqh_first)
            .zentry
            .tqe_prev = &raw mut (*wp)
            .zentry
            .tqe_next;
    } else {
        (*w).z_index
            .tqh_last = &raw mut (*wp)
            .zentry
            .tqe_next;
    }
    (*w).z_index
        .tqh_first = wp;
    (*wp)
        .zentry
        .tqe_prev = &raw mut (*w)
        .z_index
        .tqh_first;
    if args_has(args, 'd' as u_char) == 0 {
        window_set_active_pane(w, wp, 1 as ::core::ffi::c_int);
    }
    layout_fix_offsets(w);
    layout_fix_panes(w, ::core::ptr::null_mut::<window_pane>());
    events_fire_window(b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char, w);
    server_redraw_window(w);
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe extern "C" fn cmd_break_pane_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut Args = cmd_get_args(self_0);
    let mut current: *mut cmd_find_state = cmdq_get_current(item);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut source: *mut cmd_find_state = cmdq_get_source(item);
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut wl: *mut winlink = (*source).wl;
    let mut src_s: *mut session = (*source).s;
    let mut dst_s: *mut session = (*target).s;
    let mut wp: *mut window_pane = (*source).wp;
    let mut w: *mut window = (*wl).window;
    let mut old_w: *mut window = w;
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut cp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut idx: ::core::ffi::c_int = (*target).idx;
    let mut before: ::core::ffi::c_int = 0;
    let mut old_idx: ::core::ffi::c_int = (*wl).idx;
    let mut template: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut name: *const ::core::ffi::c_char = args_get(args, 'n' as u_char);
    if wp == (*w).modal {
        cmdq_error_fmt(item, |message| message.bytes(b"pane is modal"));
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if args_has(args, 'W' as u_char) != 0 {
        return cmd_break_pane_float(item, args, w, wp);
    }
    if !name.is_null() && check_name(name) == 0 {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"invalid window name: ");
            message.c_str(name);
        });
        return cmd_retval::CMD_RETURN_ERROR;
    }
    before = args_has(args, 'b' as u_char);
    if args_has(args, 'a' as u_char) != 0 || before != 0 {
        if !(*target)
            .wl
            .is_null()
        {
            idx = winlink_shuffle_up(dst_s, (*target).wl, before);
        } else {
            idx = winlink_shuffle_up(dst_s, (*dst_s).curw, before);
        }
        if idx == -1 as ::core::ffi::c_int {
            return cmd_retval::CMD_RETURN_ERROR;
        }
    }
    server_unzoom_window(w);
    if window_count_panes(w, 1 as ::core::ffi::c_int) == 1 as u_int {
        if server_link_window(
            src_s,
            wl,
            dst_s,
            idx,
            0 as ::core::ffi::c_int,
            (args_has(args, 'd' as u_char) == 0) as ::core::ffi::c_int,
            &raw mut cause,
        ) != 0 as ::core::ffi::c_int
        {
            cmdq_error_fmt(item, |message| message.c_str(cause));
            free(cause as *mut ::core::ffi::c_void);
            return cmd_retval::CMD_RETURN_ERROR;
        }
        if !name.is_null() {
            window_set_name(w, name, 0 as ::core::ffi::c_int);
            options_set_number(
                (*w).options,
                b"automatic-rename\0".as_ptr() as *const ::core::ffi::c_char,
                0 as ::core::ffi::c_longlong,
            );
        }
        server_unlink_window(src_s, wl);
        wl = winlink_find_by_window(&raw mut (*dst_s).windows, w);
        if wl.is_null() {
            return cmd_retval::CMD_RETURN_ERROR;
        }
        window_fire_pane_moved(wp, old_w, old_idx, w, (*wl).idx);
    } else {
        if idx != -1 as ::core::ffi::c_int && !winlink_find_by_index(&raw mut (*dst_s).windows, idx).is_null() {
            cmdq_error_fmt(item, |message| write!(message, "index in use: {idx}"));
            return cmd_retval::CMD_RETURN_ERROR;
        }
        if !(*wp)
            .entry
            .tqe_next
            .is_null()
        {
            (*(*wp)
                .entry
                .tqe_next)
                .entry
                .tqe_prev = (*wp)
                .entry
                .tqe_prev;
        } else {
            (*w).panes
                .tqh_last = (*wp)
                .entry
                .tqe_prev;
        }
        *(*wp)
            .entry
            .tqe_prev = (*wp)
            .entry
            .tqe_next;
        if !(*wp)
            .zentry
            .tqe_next
            .is_null()
        {
            (*(*wp)
                .zentry
                .tqe_next)
                .zentry
                .tqe_prev = (*wp)
                .zentry
                .tqe_prev;
        } else {
            (*w).z_index
                .tqh_last = (*wp)
                .zentry
                .tqe_prev;
        }
        *(*wp)
            .zentry
            .tqe_prev = (*wp)
            .zentry
            .tqe_next;
        server_client_remove_pane(wp);
        window_lost_pane(w, wp);
        layout_close_pane(wp);
        (*wp).window = window_create(
            (*old_w)
                .model
                .expect("source window must have a model owner"),
            (*w).sx,
            (*w).sy,
            (*w).xpixel,
            (*w).ypixel,
        );
        w = (*wp).window as *mut window;
        window_add_ref(w, b"cmd_break_pane_exec\0".as_ptr() as *const ::core::ffi::c_char);
        options_set_parent((*wp).options, (*w).options);
        (*wp).flags |= PANE_STYLECHANGED | PANE_THEMECHANGED;
        (*wp)
            .entry
            .tqe_next = (*w)
            .panes
            .tqh_first;
        if !(*wp)
            .entry
            .tqe_next
            .is_null()
        {
            (*(*w)
                .panes
                .tqh_first)
                .entry
                .tqe_prev = &raw mut (*wp)
                .entry
                .tqe_next;
        } else {
            (*w).panes
                .tqh_last = &raw mut (*wp)
                .entry
                .tqe_next;
        }
        (*w).panes
            .tqh_first = wp;
        (*wp)
            .entry
            .tqe_prev = &raw mut (*w)
            .panes
            .tqh_first;
        (*wp)
            .zentry
            .tqe_next = (*w)
            .z_index
            .tqh_first;
        if !(*wp)
            .zentry
            .tqe_next
            .is_null()
        {
            (*(*w)
                .z_index
                .tqh_first)
                .zentry
                .tqe_prev = &raw mut (*wp)
                .zentry
                .tqe_next;
        } else {
            (*w).z_index
                .tqh_last = &raw mut (*wp)
                .zentry
                .tqe_next;
        }
        (*w).z_index
            .tqh_first = wp;
        (*wp)
            .zentry
            .tqe_prev = &raw mut (*w)
            .z_index
            .tqh_first;
        (*w).active = wp;
        (*w).latest = tc as *mut ::core::ffi::c_void;
        free((*w).name as *mut ::core::ffi::c_void);
        if name.is_null() {
            (*w).name = default_window_name(w);
        } else {
            (*w).name = clean_name(name, 0 as ::core::ffi::c_int);
            options_set_number(
                (*w).options,
                b"automatic-rename\0".as_ptr() as *const ::core::ffi::c_char,
                0 as ::core::ffi::c_longlong,
            );
        }
        window_set_fill_cells(w);
        if idx == -1 as ::core::ffi::c_int {
            idx = (-1 as ::core::ffi::c_longlong
                - options_get_number((*dst_s).options, b"base-index\0".as_ptr() as *const ::core::ffi::c_char))
                as ::core::ffi::c_int;
        }
        wl = session_attach(dst_s, w, idx, &raw mut cause);
        layout_init(w, wp);
        (*wp).flags |= PANE_CHANGED;
        (*wp)
            .palette
            .update_from_options((*wp).options);
        window_remove_ref(w, b"cmd_break_pane_exec\0".as_ptr() as *const ::core::ffi::c_char);
        events_fire_window(b"window-created\0".as_ptr() as *const ::core::ffi::c_char, w);
        window_fire_pane_moved(wp, old_w, old_idx, w, (*wl).idx);
        if args_has(args, 'd' as u_char) == 0 {
            session_select(dst_s, (*wl).idx);
            cmd_find_from_session(current, dst_s, FindFlags::empty());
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
    if args_has(args, 'P' as u_char) != 0 {
        template = args_get(args, 'F' as u_char);
        if template.is_null() {
            template = BREAK_PANE_TEMPLATE.as_ptr();
        }
        cp = format_single(io.core_handle(), item, template, tc, dst_s, wl, wp);
        cmdq_print_c_str(item, cp);
        free(cp as *mut ::core::ffi::c_void);
    }
    return cmd_retval::CMD_RETURN_NORMAL;
}
