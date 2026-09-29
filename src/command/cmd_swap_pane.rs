use crate::app::server_client::server_client_remove_pane;
use crate::app::server_fn::server_redraw_window;
use crate::command::cmd::cmd_get_args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::events::{Notification, NotificationData, events_fire};
use crate::mux::layout::layout_fix_panes;

pub use crate::mux::window::{Pane, Window};
use crate::mux::window::{
    window_fire_pane_moved, window_pane_is_floating, window_pane_resize, window_pane_stack_remove,
    window_pop_zoom, window_push_zoom, window_set_active_pane,
};
use crate::ui::screen_redraw::redraw_invalidate_scene;
use std::ptr;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::CmdEntryFlags;
pub static cmd_swap_pane_entry: CommandEntry = CommandEntry {
    name: c"swap-pane",
    alias: Some(c"swapp"),
    args: ArgumentParseSpec {
        template: c"dDs:t:UZ",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-dDUZ] [-s src-pane] [-t dst-pane]",
    source: CommandTargetSpec {
        flag: Some(b's'),
        r#type: TargetKind::Pane,
        flags: FindFlags::DEFAULT_MARKED,
    },
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_swap_pane_exec,
};
unsafe fn cmd_swap_pane_next_tiled_pane(w: *mut Window, mut wp: *mut Pane) -> *mut Pane {
    while !wp.is_null() {
        let pane = &*wp;
        let window = &*pane.window();
        let cell = pane
            .layout_cell()
            .expect("pane must have a layout cell");
        if window
            .layout
            .is_tiled(cell)
        {
            break;
        }
        wp = crate::mux::window::window_pane_next(w, wp);
    }
    return wp;
}
unsafe fn cmd_swap_pane_prev_tiled_pane(w: *mut Window, mut wp: *mut Pane) -> *mut Pane {
    while !wp.is_null() {
        let pane = &*wp;
        let window = &*pane.window();
        let cell = pane
            .layout_cell()
            .expect("pane must have a layout cell");
        if window
            .layout
            .is_tiled(cell)
        {
            break;
        }
        wp = crate::mux::window::window_pane_previous(w, wp);
    }
    return wp;
}
unsafe fn cmd_swap_pane_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    // SAFETY: command arguments remain live for the command execution.
    let arguments = &*cmd_get_args((&raw const *command).cast_mut());
    let source = ctx.source();
    let target = ctx.target();
    let mut src_w: *mut Window = ptr::null_mut();
    let mut dst_w: *mut Window = ptr::null_mut();
    let mut tmp_wp: *mut Pane = ptr::null_mut();
    let mut src_wp: *mut Pane = ptr::null_mut();
    let mut dst_wp: *mut Pane = ptr::null_mut();
    let mut source_cell = None;
    let mut destination_cell = None;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    let mut xoff: u32 = 0;
    let mut yoff: u32 = 0;
    let mut src_idx: i32 = 0;
    let mut dst_idx: i32 = 0;
    let target_winlink_pointer = target.winlink();
    let target_winlink = &*target_winlink_pointer;
    dst_w = target_winlink.window();
    dst_wp = target.pane();
    dst_idx = target_winlink.idx;
    let source_winlink_pointer = source.winlink();
    let source_winlink = &*source_winlink_pointer;
    src_w = source_winlink.window();
    src_wp = source.pane();
    src_idx = source_winlink.idx;
    let source_modal = {
        let source_window = &*src_w;
        source_window.modal()
    };
    let destination_modal = {
        let destination_window = &*dst_w;
        destination_window.modal()
    };
    if src_wp == source_modal || dst_wp == destination_modal {
        ctx.error_fmt(|message| message.bytes(b"pane is modal"));
        return Err(CmdError);
    }
    if window_push_zoom(dst_w, 0 as i32, i32::from(arguments.flag_count(b'Z') != 0)) != 0 {
        server_redraw_window(dst_w);
    }
    if arguments.flag_count(b'D') != 0 {
        if window_pane_is_floating(dst_wp) != 0 {
            ctx.error_fmt(|message| message.bytes(b"cannot swap down on floating pane"));
            return Err(CmdError);
        }
        src_w = dst_w;
        src_wp = crate::mux::window::window_pane_next(dst_w, dst_wp);
        src_wp = cmd_swap_pane_next_tiled_pane(dst_w, src_wp);
        if src_wp.is_null() {
            src_wp = crate::mux::window::window_pane_first(dst_w);
            src_wp = cmd_swap_pane_next_tiled_pane(dst_w, src_wp);
        }
    } else if arguments.flag_count(b'U') != 0 {
        if window_pane_is_floating(dst_wp) != 0 {
            ctx.error_fmt(|message| message.bytes(b"cannot swap up on floating pane"));
            return Err(CmdError);
        }
        src_w = dst_w;
        src_wp = crate::mux::window::window_pane_previous(dst_w, dst_wp);
        src_wp = cmd_swap_pane_prev_tiled_pane(dst_w, src_wp);
        if src_wp.is_null() {
            src_wp = crate::mux::window::window_pane_last(dst_w);
            src_wp = cmd_swap_pane_prev_tiled_pane(dst_w, src_wp);
        }
    }
    if src_w != dst_w && window_push_zoom(src_w, 0 as i32, i32::from(arguments.flag_count(b'Z') != 0)) != 0 {
        server_redraw_window(src_w);
    }
    if src_wp != dst_wp {
        server_client_remove_pane(src_wp);
        server_client_remove_pane(dst_wp);
        let src_key = (*src_wp).model_key();
        let dst_key = (*dst_wp).model_key();
        let src_pane_index = (*src_w)
            .panes
            .iter()
            .position(|key| *key == src_key)
            .expect("source pane missing");
        let dst_pane_index = (*dst_w)
            .panes
            .iter()
            .position(|key| *key == dst_key)
            .expect("target pane missing");
        if src_w == dst_w {
            (*src_w)
                .panes
                .swap(src_pane_index, dst_pane_index);
        } else {
            (&mut (*src_w).panes)[src_pane_index] = dst_key;
            (&mut (*dst_w).panes)[dst_pane_index] = src_key;
        }
        let src_z_index = (*src_w)
            .z_order
            .iter()
            .position(|key| *key == src_key)
            .expect("source z entry missing");
        let dst_z_index = (*dst_w)
            .z_order
            .iter()
            .position(|key| *key == dst_key)
            .expect("target z entry missing");
        if src_w == dst_w {
            (*src_w)
                .z_order
                .swap(src_z_index, dst_z_index);
        } else {
            (&mut (*src_w).z_order)[src_z_index] = dst_key;
            (&mut (*dst_w).z_order)[dst_z_index] = src_key;
        }
        source_cell = (*src_wp).layout_cell();
        destination_cell = (*dst_wp).layout_cell();
        (*src_wp).set_window(&*dst_w);
        (*src_wp)
            .flags
            .insert(crate::mux::window::PaneFlags::STYLECHANGED | crate::mux::window::PaneFlags::THEMECHANGED);
        (*dst_wp).set_window(&*src_w);
        (*dst_wp)
            .flags
            .insert(crate::mux::window::PaneFlags::STYLECHANGED | crate::mux::window::PaneFlags::THEMECHANGED);
        (*dst_wp).set_layout_cell(source_cell);
        if let Some(cell) = source_cell {
            (*src_w)
                .layout
                .set_pane(cell, Some(dst_key));
        }
        (*src_wp).set_layout_cell(destination_cell);
        if let Some(cell) = destination_cell {
            (*dst_w)
                .layout
                .set_pane(cell, Some(src_key));
        }
        sx = (*src_wp).sx;
        sy = (*src_wp).sy;
        xoff = (*src_wp).xoff as u32;
        yoff = (*src_wp).yoff as u32;
        (*src_wp).xoff = (*dst_wp).xoff;
        (*src_wp).yoff = (*dst_wp).yoff;
        window_pane_resize(src_wp, (*dst_wp).sx, (*dst_wp).sy);
        (*dst_wp).xoff = xoff as i32;
        (*dst_wp).yoff = yoff as i32;
        window_pane_resize(dst_wp, sx, sy);
        if arguments.flag_count(b'd') == 0 {
            if src_w != dst_w {
                window_set_active_pane(src_w, dst_wp, 1 as i32);
                window_set_active_pane(dst_w, src_wp, 1 as i32);
            } else {
                tmp_wp = dst_wp;
                window_set_active_pane(src_w, tmp_wp, 1 as i32);
            }
        } else {
            let source_active = {
                let source_window = &*src_w;
                source_window.active()
            };
            if source_active == src_wp {
                window_set_active_pane(src_w, dst_wp, 1 as i32);
            }
            let destination_active = {
                let destination_window = &*dst_w;
                destination_window.active()
            };
            if destination_active == dst_wp {
                window_set_active_pane(dst_w, src_wp, 1 as i32);
            }
        }
        if src_w != dst_w {
            window_pane_stack_remove(&raw mut (*src_w).last_panes, src_wp);
            window_pane_stack_remove(&raw mut (*dst_w).last_panes, dst_wp);
            (*src_wp)
                .palette
                .update_from_options(
                    ctx.core(),
                    crate::config::options::OptionOwner::Pane((*src_wp).model_key()),
                );
            (*dst_wp)
                .palette
                .update_from_options(
                    ctx.core(),
                    crate::config::options::OptionOwner::Pane((*dst_wp).model_key()),
                );
            layout_fix_panes(&mut *src_w, None);
            redraw_invalidate_scene(src_w);
            server_redraw_window(src_w);
        }
        layout_fix_panes(&mut *dst_w, None);
        redraw_invalidate_scene(dst_w);
        server_redraw_window(dst_w);
        if src_w != dst_w {
            window_fire_pane_moved(src_wp, src_w, src_idx, dst_w, dst_idx);
            window_fire_pane_moved(dst_wp, dst_w, dst_idx, src_w, src_idx);
        }
        events_fire(Notification::WindowLayoutChanged(NotificationData::for_window(&mut *src_w)));
        if src_w != dst_w {
            events_fire(Notification::WindowLayoutChanged(NotificationData::for_window(&mut *dst_w)));
        }
    }
    if window_pop_zoom(src_w) != 0 {
        server_redraw_window(src_w);
    }
    if src_w != dst_w && window_pop_zoom(dst_w) != 0 {
        server_redraw_window(dst_w);
    }
    Ok(CmdFlow::Normal)
}
