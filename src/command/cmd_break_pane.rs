pub use crate::app::server_client::Client;
use crate::app::server_client::server_client_remove_pane;
use crate::app::server_fn::{
    server_link_window, server_redraw_session, server_redraw_window, server_status_session_group,
    server_unlink_window, server_unzoom_window,
};
use crate::app::tmux::{check_name, clean_name};
use crate::command::arguments::Args;
use crate::command::cmd::{CmdEntryFlags, CmdError, CmdFlow, CmdResult, Command};
pub use crate::command::cmd_find::FindState;
use crate::command::cmd_find::cmd_find_from_session;
use crate::config::options::number as option_number;
use crate::events::{Notification, NotificationData, events_fire};
use crate::format::format_single;
use crate::mux::layout::{
    PaneBorderLines, layout_close_pane, layout_fix_offsets, layout_fix_panes, layout_floating_args_parse,
    layout_init, layout_remove_tile,
};
use crate::mux::names::default_window_name;
pub use crate::mux::session::Session;
use crate::mux::session::{session_attach, session_select};
use crate::mux::window::window_create;
pub use crate::mux::window::{Pane, WinLink, Window};
use crate::mux::window::{
    window_add_ref, window_count_panes, window_fire_pane_moved, window_get_pane_lines, window_lost_pane,
    window_pane_is_floating, window_remove_ref, window_set_active_pane, window_set_name, winlink_find_by_index,
    winlink_find_by_window, winlink_shuffle_up,
};
use crate::ui::window_border::window_set_fill_cells;
use std::ffi::CStr;
use std::ptr;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::platform::bytes::build_c_string_or_fatal;
use crate::platform::libc_bindings::free;

pub const WINDOW_ZOOMED: i32 = 0x8 as i32;
pub const LAYOUT_CELL_FLOATING: i32 = 0x1 as i32;
pub const BREAK_PANE_TEMPLATE: &CStr = c"#{session_name}:#{window_index}.#{pane_index}";
pub static cmd_break_pane_entry: CommandEntry = CommandEntry {
    name: c"break-pane",
    alias: Some(c"breakp"),
    args: ArgumentParseSpec {
        template: c"abdPF:n:s:t:Wx:X:y:Y:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-abdPW] [-F format] [-n window-name] [-s src-pane] [-t dst-window] [-x width] [-y height] [-X x-position] [-Y y-position]",
    source: CommandTargetSpec {
        flag: Some(b's'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::WINDOW_INDEX,
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_break_pane_exec,
};
unsafe fn cmd_break_pane_float(
    ctx: &crate::command::cmd_queue::CmdCtx<'_, '_>,
    mut args: *mut Args,
    mut w: *mut Window,
    mut wp: *mut Pane,
) -> CmdResult {
    // SAFETY: command arguments outlive this handler and are only read here.
    let arguments = &*args;
    let cell = (*wp)
        .layout_cell()
        .expect("pane must have a layout cell");
    let mut cause: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut lines: PaneBorderLines = window_get_pane_lines(w);
    let mut floating_geometry = (*w)
        .layout
        .floating_geometry(cell);
    if window_pane_is_floating(wp) != 0 {
        ctx.error_fmt(|message| message.bytes(b"pane is already floating"));
        return Err(CmdError);
    }
    if (*w).flags & WINDOW_ZOOMED != 0 {
        ctx.error_fmt(|message| message.bytes(b"can't float a pane while window is zoomed"));
        return Err(CmdError);
    }
    if layout_floating_args_parse(ctx.item_id(), args, lines, w, &raw mut floating_geometry, &raw mut cause)
        != 0 as i32
    {
        ctx.error_fmt(|message| {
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
    if arguments.flag_count(b'd') == 0 {
        window_set_active_pane(w, wp, 1 as i32);
    }
    layout_fix_offsets(&mut *w);
    layout_fix_panes(&mut *w, None);
    events_fire(Notification::WindowLayoutChanged(NotificationData::for_window(&mut *w)));
    server_redraw_window(w);
    Ok(CmdFlow::Normal)
}
unsafe fn cmd_break_pane_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    let args: *mut Args = crate::command::cmd::cmd_get_args((command as *const Command).cast_mut());
    // SAFETY: command arguments outlive this handler and are only read here.
    let arguments = &*args;
    let mut current: *mut FindState = ctx.current();
    let target = ctx.target();
    let source = ctx.source();
    let mut tc: *mut Client = ctx.target_client();
    let mut wl: *mut WinLink = source.winlink();
    let mut src_s: *mut Session = source.session();
    let mut dst_s: *mut Session = target.session();
    let mut wp: *mut Pane = source.pane();
    let mut w: *mut Window = {
        let winlink = &*wl;
        winlink.window()
    };
    let mut old_w: *mut Window = w;
    let mut idx: i32 = target.index;
    let mut before: i32 = 0;
    let mut old_idx: i32 = (*wl).idx;
    let name = arguments.get(b'n');
    let modal = {
        let window = &*w;
        window.modal()
    };
    if wp == modal {
        ctx.error_fmt(|message| message.bytes(b"pane is modal"));
        return Err(CmdError);
    }
    if arguments.flag_count(b'W') != 0 {
        return cmd_break_pane_float(ctx, args, w, wp);
    }
    if let Some(name) = name
        && !check_name(name)
    {
        ctx.error_fmt(|message| {
            message.bytes(b"invalid window name: ");
            message.bytes(name);
        });
        return Err(CmdError);
    }
    before = arguments.flag_count(b'b') as i32;
    if arguments.flag_count(b'a') != 0 || before != 0 {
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
        let destination_index = (idx != -1).then_some(idx);
        if let Err(cause) =
            server_link_window(src_s, wl, dst_s, destination_index, false, arguments.flag_count(b'd') == 0)
        {
            ctx.error_fmt(|message| message.bytes(&cause));
            return Err(CmdError);
        }
        if let Some(name) = name {
            let name = build_c_string_or_fatal(|value| value.bytes(name));
            window_set_name(w, name.as_ptr(), 0 as i32);
            // SAFETY: the window owns this live option store and no other reference is held here.
            let options = &mut *(*w).options();
            options.set_number(b"automatic-rename", 0);
        }
        server_unlink_window(src_s, wl);
        wl = winlink_find_by_window(&raw mut (*dst_s).windows, w);
        if wl.is_null() {
            return Err(CmdError);
        }
        window_fire_pane_moved(wp, old_w, old_idx, w, (*wl).idx);
    } else {
        if idx != -1 as i32 && !winlink_find_by_index(&raw mut (*dst_s).windows, idx).is_null() {
            ctx.error_fmt(|message| write!(message, "index in use: {idx}"));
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
        (*wp).set_window(&*window_create((*old_w).model(), (*w).sx, (*w).sy, (*w).xpixel, (*w).ypixel));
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
        (*w).latest = match tc.as_ref() {
            Some(client) => client.model_key,
            None => None,
        };
        if let Some(name) = name {
            let name = clean_name(name, false).expect("validated window name must be cleanable");
            (*w).name = name;
            // SAFETY: the window owns this live option store and no other reference is held here.
            let options = &mut *(*w).options();
            options.set_number(b"automatic-rename", 0);
        } else {
            // SAFETY: `w` is the live window and no mutation occurs during read-only naming.
            (*w).name = default_window_name(&*w);
        }
        window_set_fill_cells(w);
        if idx == -1 as i32 {
            idx = (-1 - option_number(ctx.core(), (*dst_s).option_owner(), b"base-index")) as i32;
        }
        let mut cause = ptr::null_mut();
        wl = session_attach(dst_s, w, idx, &raw mut cause);
        layout_init(&mut *w, &mut *wp);
        (*wp)
            .flags
            .insert(crate::mux::window::PaneFlags::CHANGED);
        (*wp)
            .palette
            .update_from_options(ctx.core(), crate::config::options::OptionOwner::Pane((*wp).model_key()));
        window_remove_ref(w, b"cmd_break_pane_exec\0".as_ptr() as *const ::core::ffi::c_char);
        events_fire(Notification::WindowCreated(NotificationData::for_window(&mut *w)));
        window_fire_pane_moved(wp, old_w, old_idx, w, (*wl).idx);
        if arguments.flag_count(b'd') == 0 {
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
    if arguments.flag_count(b'P') != 0 {
        let template = arguments
            .get(b'F')
            .map_or(BREAK_PANE_TEMPLATE.to_bytes(), AsRef::as_ref);
        let expanded = format_single(ctx.core_handle(), ctx.item_id(), template, tc, dst_s, wl, wp);
        ctx.print_data(&expanded);
    }
    Ok(CmdFlow::Normal)
}
