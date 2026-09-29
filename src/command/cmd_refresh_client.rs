use crate::app::core::CoreState;
use crate::app::log::LogBytes;
pub use crate::app::server_client::Client;
use crate::app::server_client::server_client_set_flags;
use crate::app::server_fn::{server_redraw_client, server_status_client};
use crate::platform::bytes::build_c_string_or_fatal;
use crate::platform::libc_bindings::sscanf;
pub use crate::terminal::tty::Tty;
use crate::terminal::tty::{tty_clipboard_query, tty_set_size, tty_update_client_offset};
use crate::terminal::tty_keys::tty_keys_colours;
use std::ptr;

use crate::command::arguments::{Args, parse_number};
use crate::command::cmd::cmd_get_args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::CmdCtx;
use crate::control::ControlWindowSize;
use crate::events::monitor::monitor_parse;
use crate::mux::PaneId;
use crate::mux::model::ClientKey;
use crate::mux::resize::recalculate_sizes_now;
pub use crate::mux::window::Window;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::CommandTargetSpec;

pub use crate::platform::libc_bindings::INT_MAX;
pub const PANE_MINIMUM: i32 = 1 as i32;
pub const WINDOW_MINIMUM: i32 = PANE_MINIMUM;
pub const WINDOW_MAXIMUM: i32 = 10000 as i32;
use crate::command::cmd::CmdEntryFlags;

macro_rules! sscanf_bytes {
    ($value:expr, $format:expr, $($output:expr),+ $(,)?) => {
        sscanf(
            build_c_string_or_fatal(|bytes| bytes.bytes($value)).as_ptr(),
            $format.as_ptr(),
            $($output),+
        )
    };
}

pub static cmd_refresh_client_entry: CommandEntry = CommandEntry {
    name: c"refresh-client",
    alias: Some(c"refresh"),
    args: ArgumentParseSpec {
        template: c"A:B:cC:Df:r:F:lLRSt:U",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-cDlLRSU] [-A pane:state] [-B name:what:format] [-C XxY] [-f flags] [-r pane:report] [-t target-client] [adjustment]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK.union(CmdEntryFlags::CLIENT_T_FLAG),
    exec: cmd_refresh_client_exec,
};
fn cmd_refresh_client_update_subscription(core: &CoreState, target_client: ClientKey, value: &[u8]) {
    let Some(subscription) = monitor_parse(value) else {
        core.control(target_client)
            .unsubscribe(value);
        return;
    };
    core.control(target_client)
        .subscribe(subscription);
}
unsafe fn cmd_refresh_client_control_client_size(arguments: &Args, ctx: &CmdCtx<'_, '_>) -> CmdResult {
    let target_client = ctx.target_client();
    // SAFETY: the command target remains registered and exclusively serviced for this command turn.
    let client = &mut *target_client;
    let size = arguments
        .get(b'C')
        .expect("the -C flag requires a value");
    let mut w: u32 = 0;
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let client_name = client
        .name
        .as_ref()
        .map_or(b"(null)".as_slice(), |name| name.as_slice());
    if sscanf_bytes!(size, c"@%u:%ux%u", &raw mut w, &raw mut x, &raw mut y) == 3 {
        if x < WINDOW_MINIMUM as u32
            || x > WINDOW_MAXIMUM as u32
            || y < WINDOW_MINIMUM as u32
            || y > WINDOW_MAXIMUM as u32
        {
            ctx.error_fmt(|message| message.bytes(b"size too small or too big"));
            return Err(CmdError);
        }
        crate::log_debug!(
            "cmd_refresh_client_control_client_size: client {} window @{w}: size {x}x{y}",
            LogBytes::new(client_name)
        );
        if let Some(state) = client.control_state_mut() {
            state.set_window_size(
                crate::mux::WindowId::new(w),
                ControlWindowSize {
                    width: x,
                    height: y,
                },
            );
        }
        client
            .flags
            .insert(crate::app::server_client::ClientFlags::WINDOW_SIZE_CHANGED);
        recalculate_sizes_now(1 as i32);
        return Ok(CmdFlow::Normal);
    }
    if sscanf_bytes!(size, c"@%u:", &raw mut w) == 1 {
        crate::log_debug!(
            "cmd_refresh_client_control_client_size: client {} window @{w}: no size",
            LogBytes::new(client_name)
        );
        if let Some(state) = client.control_state_mut() {
            state.clear_window_size(crate::mux::WindowId::new(w));
        }
        recalculate_sizes_now(1 as i32);
        return Ok(CmdFlow::Normal);
    }
    if sscanf_bytes!(size, c"%u,%u", &raw mut x, &raw mut y) != 2
        && sscanf_bytes!(size, c"%ux%u", &raw mut x, &raw mut y) != 2
    {
        ctx.error_fmt(|message| message.bytes(b"bad size argument"));
        return Err(CmdError);
    }
    if x < WINDOW_MINIMUM as u32
        || x > WINDOW_MAXIMUM as u32
        || y < WINDOW_MINIMUM as u32
        || y > WINDOW_MAXIMUM as u32
    {
        ctx.error_fmt(|message| message.bytes(b"size too small or too big"));
        return Err(CmdError);
    }
    tty_set_size(&raw mut client.tty, x, y, 0 as u32, 0 as u32);
    client
        .flags
        .insert(crate::app::server_client::ClientFlags::SIZE_CHANGED);
    recalculate_sizes_now(1 as i32);
    Ok(CmdFlow::Normal)
}
fn parse_control_pane_update(value: &[u8]) -> Option<(PaneId, &[u8])> {
    if !value.starts_with(b"%") {
        return None;
    }
    let Some(split_index) = value
        .iter()
        .position(|byte| *byte == b':')
    else {
        return None;
    };
    let (pane_name, report) = value.split_at(split_index);
    let mut pane_id = 0;
    // SAFETY: the macro supplies a NUL-terminated copy and a pointer to this live u32 output.
    if unsafe { sscanf_bytes!(pane_name, c"%%%u", &raw mut pane_id) } != 1 {
        return None;
    }
    Some((PaneId::new(pane_id), &report[1..]))
}

fn cmd_refresh_client_update_control_pane(core: &CoreState, client: ClientKey, value: &[u8]) {
    let Some((pane_id, update)) = parse_control_pane_update(value) else {
        return;
    };
    let Some(pane) = core.with_registry(|registry| registry.pane_key_by_id(pane_id)) else {
        return;
    };
    let control = core.control(client);
    match update {
        b"on" => control.set_pane_on(pane),
        b"off" => control.set_pane_off(pane),
        b"continue" => control.continue_pane(pane),
        b"pause" => control.pause_pane(pane),
        _ => {}
    }
}

fn cmd_refresh_client_report_control_pane(core: &CoreState, tty: &mut Tty, value: &[u8]) {
    let Some((pane_id, report)) = parse_control_pane_update(value) else {
        return;
    };
    let Some((pane, mut foreground, mut background)) = core.with_registry(|registry| {
        let pane = registry.pane_key_by_id(pane_id)?;
        let pane_state = registry.pane(pane)?;
        Some((pane, pane_state.control_fg, pane_state.control_bg))
    }) else {
        return;
    };
    // SAFETY: this command exclusively services the target client's TTY for this turn.
    if unsafe { tty_keys_colours(ptr::from_mut(tty), report, &mut foreground, &mut background) }.is_err() {
        return;
    }
    core.with_registry_mut(|registry| {
        let Some(pane) = registry.pane_mut(pane) else {
            return;
        };
        if background != pane.control_bg {
            pane.flags
                .insert(crate::mux::window::PaneFlags::THEMECHANGED);
        }
        pane.control_fg = foreground;
        pane.control_bg = background;
    });
}
unsafe fn cmd_refresh_client_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    let arguments = &*cmd_get_args((command as *const Command).cast_mut());
    let has = |flag| arguments.flag_count(flag) != 0;
    let mut tc: *mut Client = ctx.target_client();
    let target_client = (*tc)
        .model_key
        .expect("command target client is not registered");
    let mut tty: *mut Tty = &raw mut (*tc).tty;
    let mut w: *mut Window = ptr::null_mut();
    let mut adjust: u32 = 0;
    if has(b'c') || has(b'L') || has(b'R') || has(b'U') || has(b'D') {
        if arguments.count() == 0 {
            adjust = 1 as u32;
        } else {
            let adjustment = arguments
                .string(0)
                .expect("the argument count was checked");
            adjust = match parse_number(adjustment, 1, INT_MAX as i64) {
                Ok(adjustment) => adjustment as u32,
                Err(cause) => {
                    ctx.error_fmt(|message| {
                        message.bytes(b"adjustment ");
                        message.bytes(cause);
                    });
                    return Err(CmdError);
                }
            };
        }
        if has(b'c') {
            (&mut *tc).set_pan_window(None);
        } else {
            let client = &*tc;
            let session = &*client.session();
            let current_winlink = &*session.current();
            w = current_winlink.window();
            if (&*tc).pan_window() != w {
                (&mut *tc).set_pan_window(Some(&*w));
                (*tc).pan_ox = (*tty).offset_x;
                (*tc).pan_oy = (*tty).offset_y;
            }
            // C's unsigned room wraps if the client fits one axis but exceeds the other.
            if has(b'L') {
                if (*tc).pan_ox > adjust {
                    (*tc).pan_ox -= adjust;
                } else {
                    (*tc).pan_ox = 0 as u32;
                }
            } else if has(b'R') {
                let pan_x = &mut (*tc).pan_ox;
                *pan_x += adjust;
                let window_width = (*w).sx;
                let room = window_width.wrapping_sub((*tty).offset_width);
                *pan_x = (*pan_x).min(room);
            } else if has(b'U') {
                if (*tc).pan_oy > adjust {
                    (*tc).pan_oy -= adjust;
                } else {
                    (*tc).pan_oy = 0 as u32;
                }
            } else if has(b'D') {
                let pan_y = &mut (*tc).pan_oy;
                *pan_y += adjust;
                let window_height = (*w).sy;
                let room = window_height.wrapping_sub((*tty).offset_height);
                *pan_y = (*pan_y).min(room);
            }
        }
        tty_update_client_offset(tc);
        server_redraw_client(tc);
        return Ok(CmdFlow::Normal);
    }
    if has(b'l') {
        tty_clipboard_query(&raw mut (*tc).tty);
        return Ok(CmdFlow::Normal);
    }
    if let Some(flags) = arguments.get(b'F') {
        server_client_set_flags(tc, flags);
    }
    if let Some(flags) = arguments.get(b'f') {
        server_client_set_flags(tc, flags);
    }
    if let Some(report) = arguments.get(b'r') {
        // SAFETY: the command target remains registered and exclusively serviced for this command turn.
        cmd_refresh_client_report_control_pane(ctx.core(), &mut *tty, report);
    }
    if has(b'A') {
        if (*tc)
            .flags
            .intersects(crate::app::server_client::ClientFlags::CONTROL)
        {
            for value in arguments.flag_values(b'A') {
                let value = value
                    .string()
                    .expect("the -A flag requires a value");
                cmd_refresh_client_update_control_pane(ctx.core(), target_client, value);
            }
            return Ok(CmdFlow::Normal);
        }
    } else if has(b'B') {
        if (*tc)
            .flags
            .intersects(crate::app::server_client::ClientFlags::CONTROL)
        {
            for value in arguments.flag_values(b'B') {
                let value = value
                    .string()
                    .expect("the -B flag requires a value");
                cmd_refresh_client_update_subscription(ctx.core(), target_client, value);
            }
            return Ok(CmdFlow::Normal);
        }
    } else if has(b'C') {
        if (*tc)
            .flags
            .intersects(crate::app::server_client::ClientFlags::CONTROL)
        {
            return cmd_refresh_client_control_client_size(arguments, ctx);
        }
    } else {
        if has(b'S') {
            (*tc)
                .flags
                .insert(crate::app::server_client::ClientFlags::STATUS_FORCE);
            server_status_client(tc);
        } else {
            (*tc)
                .flags
                .insert(crate::app::server_client::ClientFlags::STATUS_FORCE);
            server_redraw_client(tc);
        }
        return Ok(CmdFlow::Normal);
    }
    ctx.error_fmt(|message| message.bytes(b"not a control client"));
    Err(CmdError)
}
