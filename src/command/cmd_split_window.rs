use crate::app::server_client::server_client_remove_pane;
pub use crate::app::server_client::{client, key_event};
use crate::app::server_fn::{server_redraw_session, server_redraw_window, server_redraw_window_borders};
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_find::{cmd_find_from_pane, cmd_find_from_winlink_pane};
use crate::environment::{self as environment, environ_create, environ_free};
use crate::platform::libc_bindings::free;
use crate::terminal::screen::screen_set_title;
use crate::terminal::tty_keys::MouseEvent;
use std::{mem, ptr};

use crate::command::arguments::Args;
use crate::command::arguments::{args_count, args_flag_values, args_get, args_has, args_string, args_to_vector};
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command, cmd_free_argv, cmd_get_args};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{
    cmdq_error_fmt, cmdq_get_current, cmdq_get_event, cmdq_get_target, cmdq_get_target_client, cmdq_insert_hook,
    cmdq_print_c_str,
};
use crate::config::options::{
    options_find_choice, options_search, options_set_number, options_set_string_value,
};
use crate::config::options_table::OptionDef;
use crate::format::{format_single, format_single_from_target};
use crate::mux::PaneId;
use crate::mux::layout::{layout_close_pane, layout_fix_panes, layout_get_floating_cell, layout_get_tiled_cell};
pub use crate::mux::session::session;
use crate::mux::spawn::{spawn_context, spawn_pane};

use crate::mux::window::window_pane_find_by_id;
pub use crate::mux::window::{
    pane_lines, window, window_active_pane_is_over_zoom, window_get_pane_lines, window_pane,
    window_pane_get_pane_lines, window_pane_is_floating, window_pane_is_visible, window_pane_start_input,
    window_pop_zoom, window_remove_pane, window_unzoom, winlink,
};

use crate::events::events_fire;
pub use crate::events::payload::event_payload;
use crate::events::payload::{
    event_payload_create, event_payload_set_pane, event_payload_set_string, event_payload_set_target,
    event_payload_set_window,
};

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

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
pub const SPLIT_WINDOW_TEMPLATE: [::core::ffi::c_char; 46] = unsafe {
    mem::transmute::<[u8; 46], [::core::ffi::c_char; 46]>(*b"#{session_name}:#{window_index}.#{pane_index}\0")
};
use crate::command::cmd::CmdEntryFlags;
pub static cmd_new_pane_entry: cmd_entry = cmd_entry {
    name: c"new-pane",
    alias: Some(c"newp"),
    args: args_parse {
        template: c"AbB:Cc:Dde:EfF:hIkl:KLMm:Op:PR:s:S:t:T:vWx:X:y:Y:Z",
        lower: 0,
        upper: -1,
        cb: None,
    },
    usage: c"[-AbCDefhIkKLMOPvWZ] [-B border-lines] [-c start-directory] [-e environment] [-F format] [-l size] [-m message] [-p percentage] [-s style] [-S active-border-style] [-R inactive-border-style] [-T title] [-x width] [-y height] [-X x-position] [-Y y-position] [-t target-pane] [shell-command [argument ...]]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_split_window_exec,
};
pub static cmd_split_window_entry: cmd_entry = cmd_entry {
    name: c"split-window",
    alias: Some(c"splitw"),
    args: args_parse {
        template: c"bB:c:de:EfF:hIkl:m:p:PR:s:S:t:T:vWZ",
        lower: 0,
        upper: -1,
        cb: None,
    },
    usage: c"[-bdefhIklPvWZ] [-B border-lines] [-c start-directory] [-e environment] [-F format] [-l size] [-m message] [-p percentage] [-s style] [-S active-border-style] [-R inactive-border-style] [-T title] [-t target-pane] [shell-command [argument ...]]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_split_window_exec,
};
unsafe fn cmd_split_window_exec(
    command: &Command,
    item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let args: *mut Args = cmd_get_args((&raw const *command).cast_mut());
    let mut current: *mut cmd_find_state = cmdq_get_current(item);
    let target = cmdq_get_target(item);
    let mut sc: spawn_context = spawn_context {
        item: ptr::null_mut(),
        s: ptr::null_mut(),
        wl: ptr::null_mut(),
        tc: ptr::null_mut(),
        wp0: ptr::null_mut(),
        layout_cell: None,
        name: ptr::null(),
        argv: ptr::null_mut(),
        argc: 0,
        environ: ptr::null_mut(),
        idx: 0,
        cwd: ptr::null(),
        flags: 0,
    };
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut s: *mut session = target.session();
    let mut wl: *mut winlink = target.winlink();
    let mut w: *mut window = {
        let winlink = &*wl;
        winlink.window()
    };
    let mut wp: *mut window_pane = target.pane();
    let mut new_wp: *mut window_pane = ptr::null_mut();
    let mut layout_cell = None;
    let mut ep: *mut event_payload = ptr::null_mut();
    let mut new_target = cmd_find_state::default();
    let mut event: *mut key_event = cmdq_get_event(item);
    let mut input: i32 = 0;
    let mut empty: i32 = 0;
    let mut is_floating: i32 = 0;
    let mut flags: i32 = 0 as i32;
    let mut restore_zoom: i32 = 0 as i32;
    let mut template: *const ::core::ffi::c_char = ptr::null();
    let mut style: *const ::core::ffi::c_char = ptr::null();
    let mut value: *const ::core::ffi::c_char = ptr::null();
    let mut cause: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut cp: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut title: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut oe: *const OptionDef = ptr::null();
    let mut lines: pane_lines = pane_lines::PANE_LINES_SINGLE;
    let mut count: u32 = args_count(args);
    if window_active_pane_is_over_zoom(w) != 0 {
        restore_zoom = 1 as i32;
    }
    if ptr::eq(command.entry(), &cmd_new_pane_entry) {
        is_floating = (args_has(args, 'L' as u8) == 0) as i32;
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
    if args_has(args, 'O' as u8) != 0 {
        if is_floating == 0 {
            cmdq_error_fmt(item, |message| message.bytes(b"modal pane must be floating"));
            return Err(CmdError);
        }
        if !(*w)
            .modal()
            .is_null()
        {
            cmdq_error_fmt(item, |message| message.bytes(b"window already has a modal pane"));
            return Err(CmdError);
        }
    }
    if args_has(args, 'M' as u8) != 0 && is_floating != 0 {
        if event.is_null()
            || !(*event)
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
    if args_has(args, 'h' as u8) != 0 {
        flags |= SPAWN_HORIZONTAL;
    }
    if args_has(args, 'b' as u8) != 0 {
        flags |= SPAWN_BEFORE;
    }
    if args_has(args, 'f' as u8) != 0 {
        flags |= SPAWN_FULLSIZE;
    }
    if args_has(args, b'd') != 0 {
        flags |= SPAWN_DETACHED;
    }
    if args_has(args, 'Z' as u8) != 0 {
        flags |= SPAWN_ZOOM;
    }
    if args_has(args, 'O' as u8) != 0 {
        flags |= SPAWN_MODAL | SPAWN_FLOATOVERZOOM;
    }
    if is_floating != 0 && args_has(args, 'A' as u8) != 0 {
        flags |= SPAWN_FLOATOVERZOOM;
    }
    if (*w).flags & WINDOW_ZOOMED != 0 && flags & SPAWN_FLOATOVERZOOM != 0 {
        restore_zoom = 1 as i32;
    }
    input = args_has(args, 'I' as u8);
    if input != 0 || count == 1 as u32 && *args_string(args, 0 as u32) as i32 == '\0' as i32 {
        empty = 1 as i32;
    } else {
        empty = args_has(args, 'E' as u8);
    }
    if empty != 0
        && count != 0 as u32
        && (count != 1 as u32 || *args_string(args, 0 as u32) as i32 != '\0' as i32)
    {
        cmdq_error_fmt(item, |message| message.bytes(b"command cannot be given for empty pane"));
        return Err(CmdError);
    }
    if empty != 0 {
        flags |= SPAWN_EMPTY;
    }
    value = args_get(args, 'B' as u8);
    if value.is_null() {
        lines = window_get_pane_lines(w);
    } else {
        oe = options_search(b"pane-border-lines\0".as_ptr() as *const ::core::ffi::c_char);
        match options_find_choice(&*oe, ::core::ffi::CStr::from_ptr(value).to_bytes()) {
            Ok(choice) => lines = pane_lines(choice as u32),
            Err(error) => {
                cmdq_error_fmt(item, |message| {
                    message.bytes(b"pane-border-lines ");
                    message.bytes(
                        error
                            .message()
                            .to_bytes(),
                    );
                });
                return Err(CmdError);
            }
        }
    }
    if flags & SPAWN_FLOATING != 0 {
        layout_cell = layout_get_floating_cell(item, args, lines, w, wp, flags, &raw mut cause);
    } else {
        layout_cell = layout_get_tiled_cell(item, args, w, wp, flags, &raw mut cause);
    }
    if !cause.is_null() {
        cmdq_error_fmt(item, |message| message.c_str(cause));
        free(cause as *mut ::core::ffi::c_void);
        if restore_zoom != 0 {
            window_pop_zoom(w);
        }
        return Err(CmdError);
    }
    sc.item = item;
    sc.s = s;
    sc.wl = wl;
    sc.wp0 = wp;
    sc.layout_cell = layout_cell;
    args_to_vector(args, &raw mut sc.argc, &raw mut sc.argv);
    sc.environ = environ_create();
    for value in args_flag_values(args, 'e' as u8) {
        environment::put(sc.environ, value.string_ptr(), false);
    }
    sc.idx = -1 as i32;
    sc.cwd = args_get(args, 'c' as u8);
    sc.flags = flags;
    '_fail: {
        new_wp = spawn_pane(&raw mut sc, &raw mut cause);
        if new_wp.is_null() {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"create pane failed: ");
                message.c_str(cause);
            });
            free(cause as *mut ::core::ffi::c_void);
        } else {
            if args_has(args, 'K' as u8) != 0 && args_has(args, 'O' as u8) != 0 {
                (*new_wp)
                    .flags
                    .insert(crate::mux::window::PaneFlags::CAPTUREALLKEYS);
            }
            if args_has(args, 'C' as u8) != 0 && args_has(args, 'O' as u8) != 0 {
                (*new_wp)
                    .flags
                    .insert(crate::mux::window::PaneFlags::CLOSEONCLICK);
            }
            if args_has(args, 'D' as u8) != 0 && args_has(args, 'O' as u8) != 0 {
                (*new_wp)
                    .flags
                    .insert(crate::mux::window::PaneFlags::CLOSEONCANCEL);
            }
            style = args_get(args, 's' as u8);
            if !style.is_null() {
                if options_set_string_value(
                    (*new_wp).options,
                    c"window-style",
                    false,
                    ::core::ffi::CStr::from_ptr(style).to_bytes(),
                )
                .is_null()
                {
                    cmdq_error_fmt(item, |message| {
                        message.bytes(b"bad style: ");
                        message.c_str(style);
                    });
                    break '_fail;
                } else {
                    options_set_string_value(
                        (*new_wp).options,
                        c"window-active-style",
                        false,
                        ::core::ffi::CStr::from_ptr(style).to_bytes(),
                    );
                    (*new_wp)
                        .flags
                        .insert(
                            crate::mux::window::PaneFlags::REDRAW
                                | crate::mux::window::PaneFlags::STYLECHANGED
                                | crate::mux::window::PaneFlags::THEMECHANGED,
                        );
                }
            }
            style = args_get(args, 'S' as u8);
            if !style.is_null() {
                if options_set_string_value(
                    (*new_wp).options,
                    c"pane-active-border-style",
                    false,
                    ::core::ffi::CStr::from_ptr(style).to_bytes(),
                )
                .is_null()
                {
                    cmdq_error_fmt(item, |message| {
                        message.bytes(b"bad active border style: ");
                        message.c_str(style);
                    });
                    break '_fail;
                }
            }
            style = args_get(args, 'R' as u8);
            if !style.is_null() {
                if options_set_string_value(
                    (*new_wp).options,
                    c"pane-border-style",
                    false,
                    ::core::ffi::CStr::from_ptr(style).to_bytes(),
                )
                .is_null()
                {
                    cmdq_error_fmt(item, |message| {
                        message.bytes(b"bad inactive border style: ");
                        message.c_str(style);
                    });
                    break '_fail;
                }
            }
            if args_has(args, 'B' as u8) != 0 {
                options_set_number(
                    (*new_wp).options,
                    b"pane-border-lines\0".as_ptr() as *const ::core::ffi::c_char,
                    lines.0 as i64,
                );
            }
            if args_has(args, 'k' as u8) != 0 || args_has(args, 'm' as u8) != 0 {
                options_set_number(
                    (*new_wp).options,
                    b"remain-on-exit\0".as_ptr() as *const ::core::ffi::c_char,
                    3 as i64,
                );
                if args_has(args, 'm' as u8) != 0 {
                    options_set_string_value(
                        (*new_wp).options,
                        c"remain-on-exit-format",
                        false,
                        ::core::ffi::CStr::from_ptr(args_get(args, 'm' as u8)).to_bytes(),
                    );
                }
            }
            if args_has(args, 'T' as u8) != 0 {
                title = format_single_from_target(io.core_handle(), item, args_get(args, 'T' as u8));
                screen_set_title(&raw mut (*new_wp).base, title, false);
                ep = event_payload_create();
                cmd_find_from_pane(&mut new_target, new_wp, FindFlags::empty());
                event_payload_set_target(ep, &new_target);
                event_payload_set_pane(ep, b"pane\0".as_ptr() as *const ::core::ffi::c_char, new_wp);
                event_payload_set_window(ep, c"window".as_ptr(), {
                    let new_pane = &*new_wp;
                    new_pane.window()
                });
                event_payload_set_string(ep, c"new_title".as_ptr(), |value| value.c_str(title));
                events_fire(b"pane-title-changed\0".as_ptr() as *const ::core::ffi::c_char, ep);
                free(title as *mut ::core::ffi::c_void);
            }
            if input != 0 {
                match window_pane_start_input(new_wp, item, &raw mut cause) {
                    -1 => {
                        cmdq_error_fmt(item, |message| message.c_str(cause));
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
            } else if !flags & SPAWN_FLOATING != 0 && args_has(args, 'O' as u8) == 0 {
                window_pop_zoom(pane_window);
                server_redraw_window(pane_window);
            }
            server_redraw_session(s);
            if args_has(args, 'M' as u8) != 0 && is_floating != 0 {
                (*tc)
                    .tty
                    .mouse_last_pane = (*new_wp)
                    .id
                    .get() as i32;
                (*tc)
                    .tty
                    .mouse_drag_update = Some(cmd_split_window_mouse_resize);
                cmd_split_window_mouse_resize(tc, &raw mut (*event).m);
            }
            if args_has(args, 'P' as u8) != 0 {
                template = args_get(args, b'F');
                if template.is_null() {
                    template = SPLIT_WINDOW_TEMPLATE.as_ptr();
                }
                cp = format_single(io.core_handle(), item, template, tc, s, wl, new_wp);
                cmdq_print_c_str(item, cp);
                free(cp as *mut ::core::ffi::c_void);
            }
            cmd_find_from_winlink_pane(&mut new_target, wl, new_wp, FindFlags::empty());
            cmdq_insert_hook(s, item, Some(&new_target), |name| name.bytes(b"after-split-window"));
            if !sc
                .argv
                .is_null()
            {
                cmd_free_argv(sc.argc, sc.argv);
            }
            environ_free(sc.environ);
            if input != 0 {
                return Ok(CmdFlow::Wait);
            }
            if args_has(args, 'W' as u8) != 0 {
                (*new_wp).wait_item = item;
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
    if !sc
        .argv
        .is_null()
    {
        cmd_free_argv(sc.argc, sc.argv);
    }
    environ_free(sc.environ);
    Err(CmdError)
}
unsafe fn cmd_split_window_mouse_resize(mut c: *mut client, mut m: *mut MouseEvent) {
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut w: *mut window = ptr::null_mut();
    let mut layout_cell = None;
    let mut lines: pane_lines = pane_lines::PANE_LINES_SINGLE;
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
    wp = window_pane_find_by_id(PaneId::new(
        (*c).tty
            .mouse_last_pane as u32,
    ));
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
    border = (lines.0 != pane_lines::PANE_LINES_NONE.0) as i32;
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
