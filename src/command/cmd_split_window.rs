pub use crate::app::server_client::Client;
use crate::app::server_client::server_client_remove_pane;
use crate::app::server_fn::{server_redraw_session, server_redraw_window, server_redraw_window_borders};
pub use crate::command::cmd_find::FindState;
use crate::command::cmd_find::{cmd_find_from_pane, cmd_find_from_winlink_pane};
use crate::platform::libc_bindings::free;
use crate::terminal::tty_keys::MouseEvent;
use std::ffi::CStr;
use std::ptr;

use crate::command::arguments::Args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command, cmd_get_args};
use crate::config::options::OptionDef;
use crate::format::{format_single, format_single_from_target};
use crate::mux::PaneId;
use crate::mux::layout::{layout_close_pane, layout_fix_panes, layout_get_floating_cell, layout_get_tiled_cell};
pub use crate::mux::session::Session;
use crate::mux::spawn::{SpawnContext, spawn_pane};
use crate::mux::window::window_pane_find_by_id;
pub use crate::mux::window::{
    Pane, PaneBorderLines, WinLink, Window, window_active_pane_is_over_zoom, window_get_pane_lines,
    window_pane_get_pane_lines, window_pane_is_floating, window_pane_is_visible, window_pane_start_input,
    window_pop_zoom, window_remove_pane, window_unzoom,
};

use crate::events::{Notification, NotificationData, events_fire};

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

pub const PANE_MINIMUM: i32 = 1 as i32;
pub const WINDOW_ZOOMED: i32 = 0x8 as i32;
pub const SPAWN_DETACHED: i32 = 0x2 as i32;
pub const SPAWN_BEFORE: i32 = 0x8 as i32;
pub const SPAWN_FULLSIZE: i32 = 0x20 as i32;
pub const SPAWN_EMPTY: i32 = 0x40 as i32;
pub const SPAWN_ZOOM: i32 = 0x80 as i32;
pub const SPAWN_FLOATING: i32 = 0x100 as i32;
pub const SPAWN_HORIZONTAL: i32 = 0x200 as i32;
pub const SPAWN_SPLIT: i32 = 0x400 as i32;
pub const SPAWN_MODAL: i32 = 0x800 as i32;
pub const SPAWN_FLOATOVERZOOM: i32 = 0x1000 as i32;
pub const SPLIT_WINDOW_TEMPLATE: &CStr = c"#{session_name}:#{window_index}.#{pane_index}";
use crate::command::cmd::CmdEntryFlags;
pub static cmd_new_pane_entry: CommandEntry = CommandEntry {
    name: c"new-pane",
    alias: Some(c"newp"),
    args: ArgumentParseSpec {
        template: c"AbB:Cc:Dde:EfF:hIkl:KLMm:Op:PR:s:S:t:T:vWx:X:y:Y:Z",
        lower: 0,
        upper: -1,
        cb: None,
    },
    usage: c"[-AbCDefhIkKLMOPvWZ] [-B border-lines] [-c start-directory] [-e environment] [-F format] [-l size] [-m message] [-p percentage] [-s style] [-S active-border-style] [-R inactive-border-style] [-T title] [-x width] [-y height] [-X x-position] [-Y y-position] [-t target-pane] [shell-command [argument ...]]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_split_window_exec,
};
pub static cmd_split_window_entry: CommandEntry = CommandEntry {
    name: c"split-window",
    alias: Some(c"splitw"),
    args: ArgumentParseSpec {
        template: c"bB:c:de:EfF:hIkl:m:p:PR:s:S:t:T:vWZ",
        lower: 0,
        upper: -1,
        cb: None,
    },
    usage: c"[-bdefhIklPvWZ] [-B border-lines] [-c start-directory] [-e environment] [-F format] [-l size] [-m message] [-p percentage] [-s style] [-S active-border-style] [-R inactive-border-style] [-T title] [-t target-pane] [shell-command [argument ...]]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_split_window_exec,
};
unsafe fn cmd_split_window_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    let args: *mut Args = cmd_get_args((&raw const *command).cast_mut());
    // SAFETY: command arguments outlive this handler and are only read here.
    let arguments = &*args;
    let mut current: *mut FindState = ctx.current();
    let target = ctx.target();
    let mut sc = SpawnContext::default();
    let mut tc: *mut Client = ctx.target_client();
    let mut s: *mut Session = target.session();
    let mut wl: *mut WinLink = target.winlink();
    let mut w: *mut Window = {
        let winlink = &*wl;
        winlink.window()
    };
    let mut wp: *mut Pane = target.pane();
    let mut new_wp: *mut Pane = ptr::null_mut();
    let mut layout_cell = None;
    let mut new_target = FindState::default();
    let event = &mut *ctx.event();
    let mut input: i32 = 0;
    let mut empty: i32 = 0;
    let mut is_floating: i32 = 0;
    let mut flags: i32 = 0 as i32;
    let mut restore_zoom: i32 = 0 as i32;
    let mut cause: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut lines: PaneBorderLines = PaneBorderLines::PANE_LINES_SINGLE;
    let count = arguments.count();
    if window_active_pane_is_over_zoom(w) != 0 {
        restore_zoom = 1 as i32;
    }
    if ptr::eq(command.entry(), &cmd_new_pane_entry) {
        is_floating = (arguments.flag_count(b'L') == 0) as i32;
    } else {
        if window_pane_is_visible(wp) == 0 {
            restore_zoom = 0 as i32;
        }
        if restore_zoom == 0 {
            window_unzoom(w, 1 as i32);
        }
        is_floating = window_pane_is_floating(wp);
        flags |= SPAWN_SPLIT;
    }
    if arguments.flag_count(b'O') != 0 {
        if is_floating == 0 {
            ctx.error_fmt(|message| message.bytes(b"modal pane must be floating"));
            return Err(CmdError);
        }
        if !(*w)
            .modal()
            .is_null()
        {
            ctx.error_fmt(|message| message.bytes(b"window already has a modal pane"));
            return Err(CmdError);
        }
    }
    if arguments.flag_count(b'M') != 0 && is_floating != 0 {
        if !event
            .m
            .valid
            || tc.is_null()
        {
            return Ok(CmdFlow::Normal);
        }
    }
    if is_floating != 0 {
        flags |= SPAWN_FLOATING;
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
    if arguments.flag_count(b'd') != 0 {
        flags |= SPAWN_DETACHED;
    }
    if arguments.flag_count(b'Z') != 0 {
        flags |= SPAWN_ZOOM;
    }
    if arguments.flag_count(b'O') != 0 {
        flags |= SPAWN_MODAL | SPAWN_FLOATOVERZOOM;
    }
    if is_floating != 0 && arguments.flag_count(b'A') != 0 {
        flags |= SPAWN_FLOATOVERZOOM;
    }
    if (*w).flags & WINDOW_ZOOMED != 0 && flags & SPAWN_FLOATOVERZOOM != 0 {
        restore_zoom = 1 as i32;
    }
    input = arguments.flag_count(b'I') as i32;
    let has_empty_command = matches!(arguments.string(0), Some(value) if value.is_empty());
    if input != 0 || count == 1 && has_empty_command {
        empty = 1 as i32;
    } else {
        empty = arguments.flag_count(b'E') as i32;
    }
    if empty != 0 && count != 0 && (count != 1 || !has_empty_command) {
        ctx.error_fmt(|message| message.bytes(b"command cannot be given for empty pane"));
        return Err(CmdError);
    }
    if empty != 0 {
        flags |= SPAWN_EMPTY;
    }
    let border_lines = arguments.get(b'B');
    if border_lines.is_none() {
        lines = window_get_pane_lines(w);
    } else {
        let definition = OptionDef::find(b"pane-border-lines").expect("pane-border-lines is in the schema");
        match definition.choice_index(border_lines.expect("checked border lines")) {
            Ok(choice) => lines = PaneBorderLines(choice as u32),
            Err(error) => {
                ctx.error_fmt(|message| {
                    message.bytes(b"pane-border-lines ");
                    message.bytes(
                        error
                            .message()
                            .as_ref(),
                    );
                });
                return Err(CmdError);
            }
        }
    }
    if flags & SPAWN_FLOATING != 0 {
        layout_cell = layout_get_floating_cell(ctx.item_id(), args, lines, w, wp, flags, &raw mut cause);
    } else {
        layout_cell = layout_get_tiled_cell(ctx.item_id(), args, w, wp, flags, &raw mut cause);
    }
    if !cause.is_null() {
        ctx.error_fmt(|message| message.c_str(cause));
        free(cause as *mut ::core::ffi::c_void);
        if restore_zoom != 0 {
            window_pop_zoom(w);
        }
        return Err(CmdError);
    }
    sc.set_session(s.as_ref());
    sc.set_winlink(wl.as_ref());
    sc.set_pane(wp.as_ref());
    sc.layout_cell = layout_cell;
    sc.set_arguments(arguments);
    let environment = &mut sc.environment;
    for value in arguments.flag_values(b'e') {
        environment.put(
            value
                .string()
                .expect("environment flag must be a string"),
            false,
        );
    }
    sc.index = -1 as i32;
    sc.cwd = arguments
        .get(b'c')
        .map(|cwd| cwd.to_owned());
    sc.flags = flags;
    '_fail: {
        new_wp = spawn_pane(&raw mut sc, &raw mut cause, Some(ctx.item_id()), tc);
        if new_wp.is_null() {
            ctx.error_fmt(|message| {
                message.bytes(b"create pane failed: ");
                message.c_str(cause);
            });
            free(cause as *mut ::core::ffi::c_void);
        } else {
            if arguments.flag_count(b'K') != 0 && arguments.flag_count(b'O') != 0 {
                (*new_wp)
                    .flags
                    .insert(crate::mux::window::PaneFlags::CAPTUREALLKEYS);
            }
            if arguments.flag_count(b'C') != 0 && arguments.flag_count(b'O') != 0 {
                (*new_wp)
                    .flags
                    .insert(crate::mux::window::PaneFlags::CLOSEONCLICK);
            }
            if arguments.flag_count(b'D') != 0 && arguments.flag_count(b'O') != 0 {
                (*new_wp)
                    .flags
                    .insert(crate::mux::window::PaneFlags::CLOSEONCANCEL);
            }
            if let Some(style) = arguments.get(b's') {
                // SAFETY: the new pane owns this live option store and no other reference is held here.
                let options = &mut *(*new_wp).options();
                options.set_string(b"window-style", style, false);
                options.set_string(b"window-active-style", style, false);
                (*new_wp)
                    .flags
                    .insert(
                        crate::mux::window::PaneFlags::REDRAW
                            | crate::mux::window::PaneFlags::STYLECHANGED
                            | crate::mux::window::PaneFlags::THEMECHANGED,
                    );
            }
            if let Some(style) = arguments.get(b'S') {
                // SAFETY: the new pane owns this live option store and no other reference is held here.
                let options = &mut *(*new_wp).options();
                options.set_string(b"pane-active-border-style", style, false);
            }
            if let Some(style) = arguments.get(b'R') {
                // SAFETY: the new pane owns this live option store and no other reference is held here.
                let options = &mut *(*new_wp).options();
                options.set_string(b"pane-border-style", style, false);
            }
            if arguments.flag_count(b'B') != 0 {
                // SAFETY: the new pane owns this live option store and no other reference is held here.
                let options = &mut *(*new_wp).options();
                options.set_number(b"pane-border-lines", lines.0 as i64);
            }
            if arguments.flag_count(b'k') != 0 || arguments.flag_count(b'm') != 0 {
                // SAFETY: the new pane owns this live option store and no other reference is held here.
                let options = &mut *(*new_wp).options();
                options.set_number(b"remain-on-exit", 3);
                if let Some(format) = arguments.get(b'm') {
                    options.set_string(b"remain-on-exit-format", format, false);
                }
            }
            if let Some(title_format) = arguments.get(b'T') {
                let title = format_single_from_target(ctx.core_handle(), ctx.item_id(), title_format);
                (*new_wp)
                    .base
                    .set_title(&title, false);
                let mut event = NotificationData::new();
                cmd_find_from_pane(&mut new_target, new_wp, FindFlags::empty());
                event.set_target(&new_target);
                // SAFETY: the payload remains live through `events_fire` and is uniquely updated here.
                let payload = &mut *event;
                payload.set_pane(b"pane", &mut *new_wp);
                payload.set_window(b"window", {
                    let new_pane = &*new_wp;
                    &*new_pane.window()
                });
                payload.set(b"new_title", &title);
                events_fire(Notification::PaneTitleChanged(event));
            }
            if input != 0 {
                match window_pane_start_input(new_wp, ctx.item_id(), &raw mut cause) {
                    -1 => {
                        ctx.error_fmt(|message| message.c_str(cause));
                        free(cause as *mut ::core::ffi::c_void);
                        break '_fail;
                    }
                    1 => {
                        input = 0 as i32;
                    }
                    _ => {}
                }
            }
            if !flags & SPAWN_DETACHED != 0 {
                cmd_find_from_winlink_pane(&mut *current, wl, new_wp, FindFlags::empty());
            }
            let pane_window = {
                let pane = &*wp;
                pane.window()
            };
            if restore_zoom != 0 {
                window_pop_zoom(pane_window);
                server_redraw_window(pane_window);
            } else if !flags & SPAWN_FLOATING != 0 && arguments.flag_count(b'O') == 0 {
                window_pop_zoom(pane_window);
                server_redraw_window(pane_window);
            }
            server_redraw_session(s);
            if arguments.flag_count(b'M') != 0 && is_floating != 0 {
                (*tc)
                    .tty
                    .mouse_last_pane = (*new_wp)
                    .id
                    .get() as i32;
                (*tc)
                    .tty
                    .mouse_drag_update = Some(cmd_split_window_mouse_resize);
                cmd_split_window_mouse_resize(tc, &raw mut event.m);
            }
            if arguments.flag_count(b'P') != 0 {
                let template = arguments
                    .get(b'F')
                    .map_or(SPLIT_WINDOW_TEMPLATE.to_bytes(), AsRef::as_ref);
                let expanded = format_single(ctx.core_handle(), ctx.item_id(), template, tc, s, wl, new_wp);
                ctx.print_data(&expanded);
            }
            cmd_find_from_winlink_pane(&mut new_target, wl, new_wp, FindFlags::empty());
            ctx.insert_hook(Some(&new_target), |name| name.bytes(b"after-split-window"));
            if input != 0 {
                return Ok(CmdFlow::Wait);
            }
            if arguments.flag_count(b'W') != 0 {
                (*new_wp).wait_item = Some(ctx.item_id());
                return Ok(CmdFlow::Wait);
            }
            return Ok(CmdFlow::Normal);
        }
    }
    if !new_wp.is_null() {
        server_client_remove_pane(new_wp);
        if is_floating == 0 {
            layout_close_pane(new_wp);
        }
        let pane = &*wp;
        window_remove_pane(pane.window(), new_wp);
    }
    if restore_zoom != 0 || !flags & SPAWN_FLOATING != 0 {
        let pane = &*wp;
        window_pop_zoom(pane.window());
    }
    Err(CmdError)
}
unsafe fn cmd_split_window_mouse_resize(mut c: *mut Client, mut m: *mut MouseEvent) {
    let mut wp: *mut Pane = ptr::null_mut();
    let mut w: *mut Window = ptr::null_mut();
    let mut layout_cell = None;
    let mut lines: PaneBorderLines = PaneBorderLines::PANE_LINES_SINGLE;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    let mut x: i32 = 0;
    let mut y: i32 = 0;
    let mut xoff: i32 = 0;
    let mut yoff: i32 = 0;
    let mut border: i32 = 0;
    if (*c)
        .tty
        .mouse_last_pane
        == -1 as i32
    {
        return;
    }
    let (core, _) = (*c).registry_identity();
    wp = window_pane_find_by_id(
        core.state(),
        PaneId::new(
            (*c).tty
                .mouse_last_pane as u32,
        ),
    );
    if wp.is_null() || window_pane_is_floating(wp) == 0 {
        (*c).tty
            .mouse_drag_update = None;
        return;
    }
    let pane = &*wp;
    w = pane.window();
    layout_cell = pane.layout_cell();
    // External mouse coordinates can wrap before the signed drag comparison.
    x = (*m)
        .x
        .wrapping_add((*m).offset_x) as i32;
    y = (*m)
        .y
        .wrapping_add((*m).offset_y) as i32;
    if (*m).status_at == 0 as i32 && y >= (*m).status_lines as i32 {
        y -= (*m).status_lines as i32;
    } else if (*m).status_at > 0 as i32 && y >= (*m).status_at {
        y = (*m).status_at - 1 as i32;
    }
    lines = window_pane_get_pane_lines(wp);
    border = (lines.0 != PaneBorderLines::PANE_LINES_NONE.0) as i32;
    let mouse_tty = &(*c).tty;
    let drag_x = mouse_tty.mouse_drag_x;
    let drag_y = mouse_tty.mouse_drag_y;
    if x >= drag_x as i32 {
        xoff = drag_x.wrapping_add(border as u32) as i32;
        sx = (x as u32)
            .wrapping_sub(drag_x)
            .wrapping_add(1);
    } else {
        sx = drag_x
            .wrapping_sub(x as u32)
            .wrapping_add(1);
        xoff = drag_x
            .wrapping_sub(sx)
            .wrapping_add(1) as i32;
        if border != 0 {
            xoff += 1;
        }
    }
    if y >= drag_y as i32 {
        yoff = drag_y.wrapping_add(border as u32) as i32;
        sy = (y as u32)
            .wrapping_sub(drag_y)
            .wrapping_add(1);
    } else {
        sy = drag_y
            .wrapping_sub(y as u32)
            .wrapping_add(1);
        yoff = drag_y
            .wrapping_sub(sy)
            .wrapping_add(1) as i32;
        if border != 0 {
            yoff += 1;
        }
    }
    if border != 0 {
        if sx <= 2 as u32 {
            sx = PANE_MINIMUM as u32;
        } else {
            sx -= 2;
        }
        if sy <= 2 as u32 {
            sy = PANE_MINIMUM as u32;
        } else {
            sy -= 2;
        }
    }
    if sx < PANE_MINIMUM as u32 {
        sx = PANE_MINIMUM as u32;
    }
    if sy < PANE_MINIMUM as u32 {
        sy = PANE_MINIMUM as u32;
    }
    (*w).layout
        .set_size(layout_cell.expect("pane must have a layout cell"), sx, sy, xoff, yoff);
    layout_fix_panes(&mut *w, None);
    server_redraw_window(w);
    server_redraw_window_borders(w);
}
