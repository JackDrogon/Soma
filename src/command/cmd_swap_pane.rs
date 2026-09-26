use crate::app::server_client::server_client_remove_pane;
use crate::app::server_fn::server_redraw_window;
use crate::command::arguments::Args;
use crate::command::arguments::args_has;
use crate::command::cmd::cmd_get_args;
pub use crate::command::cmd::{cmd, cmd_retval};
pub use crate::command::cmd_find::cmd_find_state;
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_source, cmdq_get_target};
use crate::config::options::options_set_parent;
use crate::events::events_fire_window;
use crate::mux::layout::{layout_cell_is_tiled, layout_fix_panes};
pub use crate::mux::window::layout_cell;
pub use crate::mux::window::{window, window_pane, window_panes};
use crate::mux::window::{
    window_fire_pane_moved, window_pane_is_floating, window_pane_resize, window_pane_stack_remove,
    window_pop_zoom, window_push_zoom, window_set_active_pane,
};
use crate::ui::screen_redraw::redraw_invalidate_scene;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

pub use crate::platform::libc_bindings::{u_char, u_int};
pub const PANE_STYLECHANGED: ::core::ffi::c_int = 0x1000 as ::core::ffi::c_int;
pub const PANE_THEMECHANGED: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
use crate::command::cmd::{CmdEntryFlags, legacy_exec};
pub static cmd_swap_pane_entry: cmd_entry = cmd_entry {
    name: c"swap-pane",
    alias: Some(c"swapp"),
    args: args_parse {
        template: c"dDs:t:UZ",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-dDUZ] [-s src-pane] [-t dst-pane]",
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
    exec: legacy_exec!(cmd_swap_pane_exec),
};
unsafe extern "C" fn cmd_swap_pane_next_tiled_pane(mut wp: *mut window_pane) -> *mut window_pane {
    while !wp.is_null() && layout_cell_is_tiled((*wp).layout_cell) == 0 {
        wp = (*wp)
            .entry
            .tqe_next;
    }
    return wp;
}
unsafe extern "C" fn cmd_swap_pane_prev_tiled_pane(mut wp: *mut window_pane) -> *mut window_pane {
    while !wp.is_null() && layout_cell_is_tiled((*wp).layout_cell) == 0 {
        wp = *(*((*wp)
            .entry
            .tqe_prev as *mut window_panes))
            .tqh_last;
    }
    return wp;
}
unsafe extern "C" fn cmd_swap_pane_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut Args = cmd_get_args(self_0);
    let mut source: *mut cmd_find_state = cmdq_get_source(item);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut src_w: *mut window = ::core::ptr::null_mut::<window>();
    let mut dst_w: *mut window = ::core::ptr::null_mut::<window>();
    let mut tmp_wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut src_wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut dst_wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut src_lc: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut dst_lc: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut sx: u_int = 0;
    let mut sy: u_int = 0;
    let mut xoff: u_int = 0;
    let mut yoff: u_int = 0;
    let mut src_idx: ::core::ffi::c_int = 0;
    let mut dst_idx: ::core::ffi::c_int = 0;
    dst_w = (*(*target).wl).window;
    dst_wp = (*target).wp;
    dst_idx = (*(*target).wl).idx;
    src_w = (*(*source).wl).window;
    src_wp = (*source).wp;
    src_idx = (*(*source).wl).idx;
    if src_wp == (*src_w).modal || dst_wp == (*dst_w).modal {
        cmdq_error_fmt(item, |message| message.bytes(b"pane is modal"));
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if window_push_zoom(dst_w, 0 as ::core::ffi::c_int, args_has(args, 'Z' as u_char)) != 0 {
        server_redraw_window(dst_w);
    }
    if args_has(args, 'D' as u_char) != 0 {
        if window_pane_is_floating(dst_wp) != 0 {
            cmdq_error_fmt(item, |message| message.bytes(b"cannot swap down on floating pane"));
            return cmd_retval::CMD_RETURN_ERROR;
        }
        src_w = dst_w;
        src_wp = (*dst_wp)
            .entry
            .tqe_next;
        src_wp = cmd_swap_pane_next_tiled_pane(src_wp);
        if src_wp.is_null() {
            src_wp = (*dst_w)
                .panes
                .tqh_first;
            src_wp = cmd_swap_pane_next_tiled_pane(src_wp);
        }
    } else if args_has(args, 'U' as u_char) != 0 {
        if window_pane_is_floating(dst_wp) != 0 {
            cmdq_error_fmt(item, |message| message.bytes(b"cannot swap up on floating pane"));
            return cmd_retval::CMD_RETURN_ERROR;
        }
        src_w = dst_w;
        src_wp = *(*((*dst_wp)
            .entry
            .tqe_prev as *mut window_panes))
            .tqh_last;
        src_wp = cmd_swap_pane_prev_tiled_pane(src_wp);
        if src_wp.is_null() {
            src_wp = *(*((*dst_w)
                .panes
                .tqh_last as *mut window_panes))
                .tqh_last;
            src_wp = cmd_swap_pane_prev_tiled_pane(src_wp);
        }
    }
    if src_w != dst_w && window_push_zoom(src_w, 0 as ::core::ffi::c_int, args_has(args, 'Z' as u_char)) != 0 {
        server_redraw_window(src_w);
    }
    if src_wp != dst_wp {
        server_client_remove_pane(src_wp);
        server_client_remove_pane(dst_wp);
        tmp_wp = *(*((*dst_wp)
            .entry
            .tqe_prev as *mut window_panes))
            .tqh_last;
        if !(*dst_wp)
            .entry
            .tqe_next
            .is_null()
        {
            (*(*dst_wp)
                .entry
                .tqe_next)
                .entry
                .tqe_prev = (*dst_wp)
                .entry
                .tqe_prev;
        } else {
            (*dst_w)
                .panes
                .tqh_last = (*dst_wp)
                .entry
                .tqe_prev;
        }
        *(*dst_wp)
            .entry
            .tqe_prev = (*dst_wp)
            .entry
            .tqe_next;
        (*dst_wp)
            .entry
            .tqe_next = (*src_wp)
            .entry
            .tqe_next;
        if !(*dst_wp)
            .entry
            .tqe_next
            .is_null()
        {
            (*(*dst_wp)
                .entry
                .tqe_next)
                .entry
                .tqe_prev = &raw mut (*dst_wp)
                .entry
                .tqe_next;
        } else {
            (*src_w)
                .panes
                .tqh_last = &raw mut (*dst_wp)
                .entry
                .tqe_next;
        }
        (*dst_wp)
            .entry
            .tqe_prev = (*src_wp)
            .entry
            .tqe_prev;
        *(*dst_wp)
            .entry
            .tqe_prev = dst_wp;
        if tmp_wp == src_wp {
            tmp_wp = dst_wp;
        }
        if tmp_wp.is_null() {
            (*src_wp)
                .entry
                .tqe_next = (*dst_w)
                .panes
                .tqh_first;
            if !(*src_wp)
                .entry
                .tqe_next
                .is_null()
            {
                (*(*dst_w)
                    .panes
                    .tqh_first)
                    .entry
                    .tqe_prev = &raw mut (*src_wp)
                    .entry
                    .tqe_next;
            } else {
                (*dst_w)
                    .panes
                    .tqh_last = &raw mut (*src_wp)
                    .entry
                    .tqe_next;
            }
            (*dst_w)
                .panes
                .tqh_first = src_wp;
            (*src_wp)
                .entry
                .tqe_prev = &raw mut (*dst_w)
                .panes
                .tqh_first;
        } else {
            (*src_wp)
                .entry
                .tqe_next = (*tmp_wp)
                .entry
                .tqe_next;
            if !(*src_wp)
                .entry
                .tqe_next
                .is_null()
            {
                (*(*src_wp)
                    .entry
                    .tqe_next)
                    .entry
                    .tqe_prev = &raw mut (*src_wp)
                    .entry
                    .tqe_next;
            } else {
                (*dst_w)
                    .panes
                    .tqh_last = &raw mut (*src_wp)
                    .entry
                    .tqe_next;
            }
            (*tmp_wp)
                .entry
                .tqe_next = src_wp;
            (*src_wp)
                .entry
                .tqe_prev = &raw mut (*tmp_wp)
                .entry
                .tqe_next;
        }
        tmp_wp = *(*((*dst_wp)
            .zentry
            .tqe_prev as *mut window_panes))
            .tqh_last;
        if !(*dst_wp)
            .zentry
            .tqe_next
            .is_null()
        {
            (*(*dst_wp)
                .zentry
                .tqe_next)
                .zentry
                .tqe_prev = (*dst_wp)
                .zentry
                .tqe_prev;
        } else {
            (*dst_w)
                .z_index
                .tqh_last = (*dst_wp)
                .zentry
                .tqe_prev;
        }
        *(*dst_wp)
            .zentry
            .tqe_prev = (*dst_wp)
            .zentry
            .tqe_next;
        (*dst_wp)
            .zentry
            .tqe_next = (*src_wp)
            .zentry
            .tqe_next;
        if !(*dst_wp)
            .zentry
            .tqe_next
            .is_null()
        {
            (*(*dst_wp)
                .zentry
                .tqe_next)
                .zentry
                .tqe_prev = &raw mut (*dst_wp)
                .zentry
                .tqe_next;
        } else {
            (*src_w)
                .z_index
                .tqh_last = &raw mut (*dst_wp)
                .zentry
                .tqe_next;
        }
        (*dst_wp)
            .zentry
            .tqe_prev = (*src_wp)
            .zentry
            .tqe_prev;
        *(*dst_wp)
            .zentry
            .tqe_prev = dst_wp;
        if tmp_wp == src_wp {
            tmp_wp = dst_wp;
        }
        if tmp_wp.is_null() {
            (*src_wp)
                .zentry
                .tqe_next = (*dst_w)
                .z_index
                .tqh_first;
            if !(*src_wp)
                .zentry
                .tqe_next
                .is_null()
            {
                (*(*dst_w)
                    .z_index
                    .tqh_first)
                    .zentry
                    .tqe_prev = &raw mut (*src_wp)
                    .zentry
                    .tqe_next;
            } else {
                (*dst_w)
                    .z_index
                    .tqh_last = &raw mut (*src_wp)
                    .zentry
                    .tqe_next;
            }
            (*dst_w)
                .z_index
                .tqh_first = src_wp;
            (*src_wp)
                .zentry
                .tqe_prev = &raw mut (*dst_w)
                .z_index
                .tqh_first;
        } else {
            (*src_wp)
                .zentry
                .tqe_next = (*tmp_wp)
                .zentry
                .tqe_next;
            if !(*src_wp)
                .zentry
                .tqe_next
                .is_null()
            {
                (*(*src_wp)
                    .zentry
                    .tqe_next)
                    .zentry
                    .tqe_prev = &raw mut (*src_wp)
                    .zentry
                    .tqe_next;
            } else {
                (*dst_w)
                    .z_index
                    .tqh_last = &raw mut (*src_wp)
                    .zentry
                    .tqe_next;
            }
            (*tmp_wp)
                .zentry
                .tqe_next = src_wp;
            (*src_wp)
                .zentry
                .tqe_prev = &raw mut (*tmp_wp)
                .zentry
                .tqe_next;
        }
        src_lc = (*src_wp).layout_cell as *mut layout_cell;
        dst_lc = (*dst_wp).layout_cell as *mut layout_cell;
        (*src_lc).wp = dst_wp;
        (*dst_wp).layout_cell = src_lc as *mut layout_cell;
        (*dst_lc).wp = src_wp;
        (*src_wp).layout_cell = dst_lc as *mut layout_cell;
        (*src_wp).window = dst_w as *mut window;
        options_set_parent((*src_wp).options, (*dst_w).options);
        (*src_wp).flags |= PANE_STYLECHANGED | PANE_THEMECHANGED;
        (*dst_wp).window = src_w as *mut window;
        options_set_parent((*dst_wp).options, (*src_w).options);
        (*dst_wp).flags |= PANE_STYLECHANGED | PANE_THEMECHANGED;
        sx = (*src_wp).sx;
        sy = (*src_wp).sy;
        xoff = (*src_wp).xoff as u_int;
        yoff = (*src_wp).yoff as u_int;
        (*src_wp).xoff = (*dst_wp).xoff;
        (*src_wp).yoff = (*dst_wp).yoff;
        window_pane_resize(src_wp, (*dst_wp).sx, (*dst_wp).sy);
        (*dst_wp).xoff = xoff as ::core::ffi::c_int;
        (*dst_wp).yoff = yoff as ::core::ffi::c_int;
        window_pane_resize(dst_wp, sx, sy);
        if args_has(args, 'd' as u_char) == 0 {
            if src_w != dst_w {
                window_set_active_pane(src_w, dst_wp, 1 as ::core::ffi::c_int);
                window_set_active_pane(dst_w, src_wp, 1 as ::core::ffi::c_int);
            } else {
                tmp_wp = dst_wp;
                window_set_active_pane(src_w, tmp_wp, 1 as ::core::ffi::c_int);
            }
        } else {
            if (*src_w).active == src_wp {
                window_set_active_pane(src_w, dst_wp, 1 as ::core::ffi::c_int);
            }
            if (*dst_w).active == dst_wp {
                window_set_active_pane(dst_w, src_wp, 1 as ::core::ffi::c_int);
            }
        }
        if src_w != dst_w {
            window_pane_stack_remove(&raw mut (*src_w).last_panes, src_wp);
            window_pane_stack_remove(&raw mut (*dst_w).last_panes, dst_wp);
            (*src_wp)
                .palette
                .update_from_options((*src_wp).options);
            (*dst_wp)
                .palette
                .update_from_options((*dst_wp).options);
            layout_fix_panes(src_w, ::core::ptr::null_mut::<window_pane>());
            redraw_invalidate_scene(src_w);
            server_redraw_window(src_w);
        }
        layout_fix_panes(dst_w, ::core::ptr::null_mut::<window_pane>());
        redraw_invalidate_scene(dst_w);
        server_redraw_window(dst_w);
        if src_w != dst_w {
            window_fire_pane_moved(src_wp, src_w, src_idx, dst_w, dst_idx);
            window_fire_pane_moved(dst_wp, dst_w, dst_idx, src_w, src_idx);
        }
        events_fire_window(b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char, src_w);
        if src_w != dst_w {
            events_fire_window(b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char, dst_w);
        }
    }
    if window_pop_zoom(src_w) != 0 {
        server_redraw_window(src_w);
    }
    if src_w != dst_w && window_pop_zoom(dst_w) != 0 {
        server_redraw_window(dst_w);
    }
    return cmd_retval::CMD_RETURN_NORMAL;
}
