use crate::app::server_fn::server_redraw_window;
use crate::command::cmd::{CmdFlow, CmdResult, Command};
use crate::command::cmd_find::cmd_find_from_winlink_pane;
pub use crate::command::cmd_find::cmd_find_state;
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_get_current, cmdq_get_target};
pub use crate::mux::window::{window, window_pane, winlink};
use crate::mux::window::{
    window_pane_first, window_pane_last, window_pane_next, window_pane_previous, window_pane_resize,
    window_pop_zoom, window_push_zoom, window_set_active_pane,
};
use crate::ui::screen_redraw::redraw_invalidate_scene;
use std::ptr;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

use crate::command::cmd::CmdEntryFlags;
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
    exec: cmd_rotate_window_exec,
};
unsafe fn cmd_rotate_window_exec(
    command: &Command,
    item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    // SAFETY: command arguments remain live for the command execution.
    let arguments = &*crate::command::cmd::cmd_get_args((command as *const Command).cast_mut());
    let mut current: *mut cmd_find_state = cmdq_get_current(item);
    let target = cmdq_get_target(item);
    let mut wl: *mut winlink = target.winlink();
    let winlink = &*wl;
    let mut w: *mut window = winlink.window();
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut wp2: *mut window_pane = ptr::null_mut();
    let mut layout_cell = None;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    let mut xoff: u32 = 0;
    let mut yoff: u32 = 0;
    window_push_zoom(w, 0 as i32, i32::from(arguments.flag_count(b'Z') != 0));
    if arguments.flag_count(b'D') != 0 {
        (*w).panes
            .rotate_right(1);
        wp = window_pane_first(w);
        layout_cell = (*wp).layout_cell();
        xoff = (*wp).xoff as u32;
        yoff = (*wp).yoff as u32;
        sx = (*wp).sx;
        sy = (*wp).sy;
        wp = window_pane_first(w);
        while !wp.is_null() {
            wp2 = window_pane_next(w, wp);
            if wp2.is_null() {
                break;
            }
            let cell = (*wp2).layout_cell();
            (*wp).set_layout_cell(cell);
            if let Some(cell) = cell {
                (*w).layout
                    .set_pane(cell, Some((*wp).model_key()));
            }
            (*wp).xoff = (*wp2).xoff;
            (*wp).yoff = (*wp2).yoff;
            window_pane_resize(wp, (*wp2).sx, (*wp2).sy);
            wp = window_pane_next(w, wp);
        }
        (*wp).set_layout_cell(layout_cell);
        if let Some(cell) = layout_cell {
            (*w).layout
                .set_pane(cell, Some((*wp).model_key()));
        }
        (*wp).xoff = xoff as i32;
        (*wp).yoff = yoff as i32;
        window_pane_resize(wp, sx, sy);
        let active_pane = {
            let window = &*w;
            window.active()
        };
        wp = window_pane_previous(w, active_pane);
        if wp.is_null() {
            wp = window_pane_last(w);
        }
    } else {
        (*w).panes
            .rotate_left(1);
        wp = window_pane_last(w);
        layout_cell = (*wp).layout_cell();
        xoff = (*wp).xoff as u32;
        yoff = (*wp).yoff as u32;
        sx = (*wp).sx;
        sy = (*wp).sy;
        wp = window_pane_last(w);
        while !wp.is_null() {
            wp2 = window_pane_previous(w, wp);
            if wp2.is_null() {
                break;
            }
            let cell = (*wp2).layout_cell();
            (*wp).set_layout_cell(cell);
            if let Some(cell) = cell {
                (*w).layout
                    .set_pane(cell, Some((*wp).model_key()));
            }
            (*wp).xoff = (*wp2).xoff;
            (*wp).yoff = (*wp2).yoff;
            window_pane_resize(wp, (*wp2).sx, (*wp2).sy);
            wp = window_pane_previous(w, wp);
        }
        (*wp).set_layout_cell(layout_cell);
        if let Some(cell) = layout_cell {
            (*w).layout
                .set_pane(cell, Some((*wp).model_key()));
        }
        (*wp).xoff = xoff as i32;
        (*wp).yoff = yoff as i32;
        window_pane_resize(wp, sx, sy);
        let active_pane = {
            let window = &*w;
            window.active()
        };
        wp = window_pane_next(w, active_pane);
        if wp.is_null() {
            wp = window_pane_first(w);
        }
    }
    window_set_active_pane(w, wp, 1 as i32);
    cmd_find_from_winlink_pane(&mut *current, wl, wp, FindFlags::empty());
    window_pop_zoom(w);
    redraw_invalidate_scene(w);
    server_redraw_window(w);
    Ok(CmdFlow::Normal)
}
