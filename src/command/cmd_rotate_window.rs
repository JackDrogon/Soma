use crate::app::server_fn::server_redraw_window;
use crate::command::arguments::Args;
use crate::command::arguments::args_has;
use crate::command::cmd::cmd_get_args;
pub use crate::command::cmd::{cmd, cmd_retval};
use crate::command::cmd_find::cmd_find_from_winlink_pane;
pub use crate::command::cmd_find::cmd_find_state;
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_get_current, cmdq_get_target};
use crate::mux::window::{
    layout_cell, window_pane_resize, window_panes, window_pop_zoom, window_push_zoom, window_set_active_pane,
};
pub use crate::mux::window::{window, window_pane, winlink};
use crate::ui::screen_redraw::redraw_invalidate_scene;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

use crate::command::cmd::{CmdEntryFlags, legacy_exec};
pub use crate::platform::libc_bindings::{u_char, u_int};
pub static cmd_rotate_window_entry: cmd_entry = cmd_entry {
    name: c"rotate-window",
    alias: Some(c"rotatew"),
    args: args_parse {
        template: c"Dt:UZ",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-DUZ] [-t target-window]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: legacy_exec!(cmd_rotate_window_exec),
};
unsafe extern "C" fn cmd_rotate_window_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut Args = cmd_get_args(self_0);
    let mut current: *mut cmd_find_state = cmdq_get_current(item);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut wl: *mut winlink = (*target).wl;
    let mut w: *mut window = (*wl).window;
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut wp2: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut lc: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut sx: u_int = 0;
    let mut sy: u_int = 0;
    let mut xoff: u_int = 0;
    let mut yoff: u_int = 0;
    window_push_zoom(w, 0 as ::core::ffi::c_int, args_has(args, 'Z' as u_char));
    if args_has(args, 'D' as u_char) != 0 {
        wp = *(*((*w)
            .panes
            .tqh_last as *mut window_panes))
            .tqh_last;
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
        lc = (*wp).layout_cell as *mut layout_cell;
        xoff = (*wp).xoff as u_int;
        yoff = (*wp).yoff as u_int;
        sx = (*wp).sx;
        sy = (*wp).sy;
        wp = (*w)
            .panes
            .tqh_first;
        while !wp.is_null() {
            wp2 = (*wp)
                .entry
                .tqe_next;
            if wp2.is_null() {
                break;
            }
            (*wp).layout_cell = (*wp2).layout_cell;
            if !(*wp)
                .layout_cell
                .is_null()
            {
                (*(*wp).layout_cell).wp = wp;
            }
            (*wp).xoff = (*wp2).xoff;
            (*wp).yoff = (*wp2).yoff;
            window_pane_resize(wp, (*wp2).sx, (*wp2).sy);
            wp = (*wp)
                .entry
                .tqe_next;
        }
        (*wp).layout_cell = lc as *mut layout_cell;
        if !(*wp)
            .layout_cell
            .is_null()
        {
            (*(*wp).layout_cell).wp = wp;
        }
        (*wp).xoff = xoff as ::core::ffi::c_int;
        (*wp).yoff = yoff as ::core::ffi::c_int;
        window_pane_resize(wp, sx, sy);
        wp = *(*((*(*w).active)
            .entry
            .tqe_prev as *mut window_panes))
            .tqh_last;
        if wp.is_null() {
            wp = *(*((*w)
                .panes
                .tqh_last as *mut window_panes))
                .tqh_last;
        }
    } else {
        wp = (*w)
            .panes
            .tqh_first;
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
        (*wp)
            .entry
            .tqe_next = ::core::ptr::null_mut::<window_pane>();
        (*wp)
            .entry
            .tqe_prev = (*w)
            .panes
            .tqh_last;
        *(*w)
            .panes
            .tqh_last = wp;
        (*w).panes
            .tqh_last = &raw mut (*wp)
            .entry
            .tqe_next;
        lc = (*wp).layout_cell as *mut layout_cell;
        xoff = (*wp).xoff as u_int;
        yoff = (*wp).yoff as u_int;
        sx = (*wp).sx;
        sy = (*wp).sy;
        wp = *(*((*w)
            .panes
            .tqh_last as *mut window_panes))
            .tqh_last;
        while !wp.is_null() {
            wp2 = *(*((*wp)
                .entry
                .tqe_prev as *mut window_panes))
                .tqh_last;
            if wp2.is_null() {
                break;
            }
            (*wp).layout_cell = (*wp2).layout_cell;
            if !(*wp)
                .layout_cell
                .is_null()
            {
                (*(*wp).layout_cell).wp = wp;
            }
            (*wp).xoff = (*wp2).xoff;
            (*wp).yoff = (*wp2).yoff;
            window_pane_resize(wp, (*wp2).sx, (*wp2).sy);
            wp = *(*((*wp)
                .entry
                .tqe_prev as *mut window_panes))
                .tqh_last;
        }
        (*wp).layout_cell = lc as *mut layout_cell;
        if !(*wp)
            .layout_cell
            .is_null()
        {
            (*(*wp).layout_cell).wp = wp;
        }
        (*wp).xoff = xoff as ::core::ffi::c_int;
        (*wp).yoff = yoff as ::core::ffi::c_int;
        window_pane_resize(wp, sx, sy);
        wp = (*(*w).active)
            .entry
            .tqe_next;
        if wp.is_null() {
            wp = (*w)
                .panes
                .tqh_first;
        }
    }
    window_set_active_pane(w, wp, 1 as ::core::ffi::c_int);
    cmd_find_from_winlink_pane(current, wl, wp, FindFlags::empty());
    window_pop_zoom(w);
    redraw_invalidate_scene(w);
    server_redraw_window(w);
    return cmd_retval::CMD_RETURN_NORMAL;
}
