use crate::app::server_client::server_client_remove_pane;
pub use crate::app::server_client::{client, key_event, mouse_event};
use crate::app::server_fn::{
    server_redraw_session, server_redraw_window, server_redraw_window_borders,
};
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_find::{cmd_find_from_pane, cmd_find_from_winlink_pane};
use crate::environment::{environ, environ_create, environ_free, environ_put};
use crate::platform::libc_bindings::free;
use crate::terminal::screen::screen_set_title;

pub use crate::command::arguments::args;
use crate::command::arguments::{
    args_count, args_first_value, args_get, args_has, args_next_value, args_string, args_to_vector,
    args_value,
};
pub use crate::command::cmd::{cmd, cmd_retval};
use crate::command::cmd::{cmd_free_argv, cmd_get_args, cmd_get_entry};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{
    cmdq_error_fmt, cmdq_get_current, cmdq_get_event, cmdq_get_target, cmdq_get_target_client,
    cmdq_insert_hook, cmdq_print_c_str,
};
use crate::config::options::{
    options_find_choice, options_search, options_set_number, options_set_string,
    options_table_entry,
};
use crate::format::{format_single, format_single_from_target};
use crate::mux::PaneId;
use crate::mux::layout::{
    layout_close_pane, layout_fix_panes, layout_get_floating_cell, layout_get_tiled_cell,
    layout_set_size,
};
pub use crate::mux::session::session;
use crate::mux::spawn::{spawn_context, spawn_pane};
use crate::mux::window::window_pane_find_by_id;
pub use crate::mux::window::{
    layout_cell, pane_lines, window, window_active_pane_is_over_zoom, window_get_pane_lines,
    window_pane, window_pane_get_pane_lines, window_pane_is_floating, window_pane_is_visible,
    window_pane_start_input, window_pop_zoom, window_remove_pane, window_unzoom, winlink,
};

use crate::events::events_fire;
pub use crate::events::payload::event_payload;
use crate::events::payload::{
    event_payload_create, event_payload_set_pane, event_payload_set_string,
    event_payload_set_target, event_payload_set_window,
};

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};

pub use crate::platform::libc_bindings::{u_char, u_int};
pub const PANE_MINIMUM: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const PANE_REDRAW: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const PANE_STYLECHANGED: ::core::ffi::c_int = 0x1000 as ::core::ffi::c_int;
pub const PANE_THEMECHANGED: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const PANE_CLOSEONCLICK: ::core::ffi::c_int = 0x80000 as ::core::ffi::c_int;
pub const PANE_CAPTUREALLKEYS: ::core::ffi::c_int = 0x100000 as ::core::ffi::c_int;
pub const PANE_CLOSEONCANCEL: ::core::ffi::c_int = 0x400000 as ::core::ffi::c_int;
pub const WINDOW_ZOOMED: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const SPAWN_DETACHED: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const SPAWN_BEFORE: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const SPAWN_FULLSIZE: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const SPAWN_EMPTY: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const SPAWN_ZOOM: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const SPAWN_FLOATING: ::core::ffi::c_int = 0x100 as ::core::ffi::c_int;
pub const SPAWN_HORIZONTAL: ::core::ffi::c_int = 0x200 as ::core::ffi::c_int;
pub const SPAWN_SPLIT: ::core::ffi::c_int = 0x400 as ::core::ffi::c_int;
pub const SPAWN_MODAL: ::core::ffi::c_int = 0x800 as ::core::ffi::c_int;
pub const SPAWN_FLOATOVERZOOM: ::core::ffi::c_int = 0x1000 as ::core::ffi::c_int;
pub const SPLIT_WINDOW_TEMPLATE: [::core::ffi::c_char; 46] = unsafe {
    ::core::mem::transmute::<[u8; 46], [::core::ffi::c_char; 46]>(
        *b"#{session_name}:#{window_index}.#{pane_index}\0",
    )
};
#[unsafe(no_mangle)]
pub static mut cmd_new_pane_entry: cmd_entry = cmd_entry {
    name: b"new-pane\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"newp\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"AbB:Cc:Dde:EfF:hIkl:KLMm:Op:PR:s:S:t:T:vWx:X:y:Y:Z\0".as_ptr()
            as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: -1 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-AbCDefhIkKLMOPvWZ] [-B border-lines] [-c start-directory] [-e environment] [-F format] [-l size] [-m message] [-p percentage] [-s style] [-S active-border-style] [-R inactive-border-style] [-T title] [-x width] [-y height] [-X x-position] [-Y y-position] [-t target-pane] [shell-command [argument ...]]\0"
        .as_ptr() as *const ::core::ffi::c_char,
    source: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    target: cmd_entry_flag {
        flag: 't' as ::core::ffi::c_char,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0 as ::core::ffi::c_int,
    },
    flags: 0 as ::core::ffi::c_int,
    exec: Some(cmd_split_window_exec as unsafe extern "C" fn(*mut cmd, *mut cmdq_item, &mut crate::app::driver::IoContext<'_>) -> cmd_retval),
};
#[unsafe(no_mangle)]
pub static mut cmd_split_window_entry: cmd_entry = cmd_entry {
    name: b"split-window\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"splitw\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"bB:c:de:EfF:hIkl:m:p:PR:s:S:t:T:vWZ\0".as_ptr()
            as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: -1 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-bdefhIklPvWZ] [-B border-lines] [-c start-directory] [-e environment] [-F format] [-l size] [-m message] [-p percentage] [-s style] [-S active-border-style] [-R inactive-border-style] [-T title] [-t target-pane] [shell-command [argument ...]]\0"
        .as_ptr() as *const ::core::ffi::c_char,
    source: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    target: cmd_entry_flag {
        flag: 't' as ::core::ffi::c_char,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0 as ::core::ffi::c_int,
    },
    flags: 0 as ::core::ffi::c_int,
    exec: Some(cmd_split_window_exec as unsafe extern "C" fn(*mut cmd, *mut cmdq_item, &mut crate::app::driver::IoContext<'_>) -> cmd_retval),
};
unsafe extern "C" fn cmd_split_window_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut current: *mut cmd_find_state = cmdq_get_current(item);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut sc: spawn_context = spawn_context {
        item: ::core::ptr::null_mut::<cmdq_item>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        tc: ::core::ptr::null_mut::<client>(),
        wp0: ::core::ptr::null_mut::<window_pane>(),
        lc: ::core::ptr::null_mut::<layout_cell>(),
        name: ::core::ptr::null::<::core::ffi::c_char>(),
        argv: ::core::ptr::null_mut::<*mut ::core::ffi::c_char>(),
        argc: 0,
        environ: ::core::ptr::null_mut::<environ>(),
        idx: 0,
        cwd: ::core::ptr::null::<::core::ffi::c_char>(),
        flags: 0,
    };
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut s: *mut session = (*target).s;
    let mut wl: *mut winlink = (*target).wl;
    let mut w: *mut window = (*wl).window;
    let mut wp: *mut window_pane = (*target).wp;
    let mut new_wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut lc: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut ep: *mut event_payload = ::core::ptr::null_mut::<event_payload>();
    let mut fs: cmd_find_state = cmd_find_state {
        flags: 0,
        current: ::core::ptr::null_mut::<cmd_find_state>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        w: ::core::ptr::null_mut::<window>(),
        wp: ::core::ptr::null_mut::<window_pane>(),
        idx: 0,
    };
    let mut event: *mut key_event = cmdq_get_event(item);
    let mut input: ::core::ffi::c_int = 0;
    let mut empty: ::core::ffi::c_int = 0;
    let mut is_floating: ::core::ffi::c_int = 0;
    let mut flags: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut restore_zoom: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut template: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut style: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut value: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut cp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut title: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut oe: *const options_table_entry = ::core::ptr::null::<options_table_entry>();
    let mut av: *mut args_value = ::core::ptr::null_mut::<args_value>();
    let mut lines: pane_lines = pane_lines::PANE_LINES_SINGLE;
    let mut count: u_int = args_count(args);
    if window_active_pane_is_over_zoom(w) != 0 {
        restore_zoom = 1 as ::core::ffi::c_int;
    }
    if cmd_get_entry(self_0) == &raw const cmd_new_pane_entry {
        is_floating = (args_has(args, 'L' as u_char) == 0) as ::core::ffi::c_int;
    } else {
        if window_pane_is_visible(wp) == 0 {
            restore_zoom = 0 as ::core::ffi::c_int;
        }
        if restore_zoom == 0 {
            window_unzoom(w, 1 as ::core::ffi::c_int);
        }
        is_floating = window_pane_is_floating(wp);
        flags |= SPAWN_SPLIT;
    }
    if args_has(args, 'O' as u_char) != 0 {
        if is_floating == 0 {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"modal pane must be floating")
            });
            return cmd_retval::CMD_RETURN_ERROR;
        }
        if !(*w).modal.is_null() {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"window already has a modal pane")
            });
            return cmd_retval::CMD_RETURN_ERROR;
        }
    }
    if args_has(args, 'M' as u_char) != 0 && is_floating != 0 {
        if event.is_null() || (*event).m.valid == 0 || tc.is_null() {
            return cmd_retval::CMD_RETURN_NORMAL;
        }
    }
    if is_floating != 0 {
        flags |= SPAWN_FLOATING;
    }
    if args_has(args, 'h' as u_char) != 0 {
        flags |= SPAWN_HORIZONTAL;
    }
    if args_has(args, 'b' as u_char) != 0 {
        flags |= SPAWN_BEFORE;
    }
    if args_has(args, 'f' as u_char) != 0 {
        flags |= SPAWN_FULLSIZE;
    }
    if args_has(args, 'd' as u_char) != 0 {
        flags |= SPAWN_DETACHED;
    }
    if args_has(args, 'Z' as u_char) != 0 {
        flags |= SPAWN_ZOOM;
    }
    if args_has(args, 'O' as u_char) != 0 {
        flags |= SPAWN_MODAL | SPAWN_FLOATOVERZOOM;
    }
    if is_floating != 0 && args_has(args, 'A' as u_char) != 0 {
        flags |= SPAWN_FLOATOVERZOOM;
    }
    if (*w).flags & WINDOW_ZOOMED != 0 && flags & SPAWN_FLOATOVERZOOM != 0 {
        restore_zoom = 1 as ::core::ffi::c_int;
    }
    input = args_has(args, 'I' as u_char);
    if input != 0
        || count == 1 as u_int
            && *args_string(args, 0 as u_int) as ::core::ffi::c_int == '\0' as ::core::ffi::c_int
    {
        empty = 1 as ::core::ffi::c_int;
    } else {
        empty = args_has(args, 'E' as u_char);
    }
    if empty != 0
        && count != 0 as u_int
        && (count != 1 as u_int
            || *args_string(args, 0 as u_int) as ::core::ffi::c_int != '\0' as ::core::ffi::c_int)
    {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"command cannot be given for empty pane")
        });
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if empty != 0 {
        flags |= SPAWN_EMPTY;
    }
    value = args_get(args, 'B' as u_char);
    if value.is_null() {
        lines = window_get_pane_lines(w);
    } else {
        oe = options_search(b"pane-border-lines\0".as_ptr() as *const ::core::ffi::c_char);
        lines = pane_lines(options_find_choice(oe, value, &raw mut cause) as ::core::ffi::c_uint);
        if !cause.is_null() {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"pane-border-lines ");
                message.c_str(cause);
            });
            free(cause as *mut ::core::ffi::c_void);
            return cmd_retval::CMD_RETURN_ERROR;
        }
    }
    if flags & SPAWN_FLOATING != 0 {
        lc = layout_get_floating_cell(item, args, lines, w, wp, flags, &raw mut cause);
    } else {
        lc = layout_get_tiled_cell(item, args, w, wp, flags, &raw mut cause);
    }
    if !cause.is_null() {
        cmdq_error_fmt(item, |message| message.c_str(cause));
        free(cause as *mut ::core::ffi::c_void);
        if restore_zoom != 0 {
            window_pop_zoom(w);
        }
        return cmd_retval::CMD_RETURN_ERROR;
    }
    sc.item = item;
    sc.s = s;
    sc.wl = wl;
    sc.wp0 = wp;
    sc.lc = lc;
    args_to_vector(args, &raw mut sc.argc, &raw mut sc.argv);
    sc.environ = environ_create();
    av = args_first_value(args, 'e' as u_char);
    while !av.is_null() {
        environ_put(
            sc.environ,
            (*av).c2rust_unnamed.string,
            0 as ::core::ffi::c_int,
        );
        av = args_next_value(av);
    }
    sc.idx = -1 as ::core::ffi::c_int;
    sc.cwd = args_get(args, 'c' as u_char);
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
            if args_has(args, 'K' as u_char) != 0 && args_has(args, 'O' as u_char) != 0 {
                (*new_wp).flags |= PANE_CAPTUREALLKEYS;
            }
            if args_has(args, 'C' as u_char) != 0 && args_has(args, 'O' as u_char) != 0 {
                (*new_wp).flags |= PANE_CLOSEONCLICK;
            }
            if args_has(args, 'D' as u_char) != 0 && args_has(args, 'O' as u_char) != 0 {
                (*new_wp).flags |= PANE_CLOSEONCANCEL;
            }
            style = args_get(args, 's' as u_char);
            if !style.is_null() {
                if options_set_string(
                    (*new_wp).options,
                    b"window-style\0".as_ptr() as *const ::core::ffi::c_char,
                    0 as ::core::ffi::c_int,
                    b"%s\0".as_ptr() as *const ::core::ffi::c_char,
                    style,
                )
                .is_null()
                {
                    cmdq_error_fmt(item, |message| {
                        message.bytes(b"bad style: ");
                        message.c_str(style);
                    });
                    break '_fail;
                } else {
                    options_set_string(
                        (*new_wp).options,
                        b"window-active-style\0".as_ptr() as *const ::core::ffi::c_char,
                        0 as ::core::ffi::c_int,
                        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
                        style,
                    );
                    (*new_wp).flags |= PANE_REDRAW | PANE_STYLECHANGED | PANE_THEMECHANGED;
                }
            }
            style = args_get(args, 'S' as u_char);
            if !style.is_null() {
                if options_set_string(
                    (*new_wp).options,
                    b"pane-active-border-style\0".as_ptr() as *const ::core::ffi::c_char,
                    0 as ::core::ffi::c_int,
                    b"%s\0".as_ptr() as *const ::core::ffi::c_char,
                    style,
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
            style = args_get(args, 'R' as u_char);
            if !style.is_null() {
                if options_set_string(
                    (*new_wp).options,
                    b"pane-border-style\0".as_ptr() as *const ::core::ffi::c_char,
                    0 as ::core::ffi::c_int,
                    b"%s\0".as_ptr() as *const ::core::ffi::c_char,
                    style,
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
            if args_has(args, 'B' as u_char) != 0 {
                options_set_number(
                    (*new_wp).options,
                    b"pane-border-lines\0".as_ptr() as *const ::core::ffi::c_char,
                    lines.0 as ::core::ffi::c_longlong,
                );
            }
            if args_has(args, 'k' as u_char) != 0 || args_has(args, 'm' as u_char) != 0 {
                options_set_number(
                    (*new_wp).options,
                    b"remain-on-exit\0".as_ptr() as *const ::core::ffi::c_char,
                    3 as ::core::ffi::c_longlong,
                );
                if args_has(args, 'm' as u_char) != 0 {
                    options_set_string(
                        (*new_wp).options,
                        b"remain-on-exit-format\0".as_ptr() as *const ::core::ffi::c_char,
                        0 as ::core::ffi::c_int,
                        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
                        args_get(args, 'm' as u_char),
                    );
                }
            }
            if args_has(args, 'T' as u_char) != 0 {
                title = format_single_from_target(
                    io.core_handle(),
                    item,
                    args_get(args, 'T' as u_char),
                );
                screen_set_title(&raw mut (*new_wp).base, title, 0 as ::core::ffi::c_int);
                ep = event_payload_create();
                cmd_find_from_pane(&raw mut fs, new_wp, 0 as ::core::ffi::c_int);
                event_payload_set_target(ep, &raw mut fs);
                event_payload_set_pane(
                    ep,
                    b"pane\0".as_ptr() as *const ::core::ffi::c_char,
                    new_wp,
                );
                event_payload_set_window(
                    ep,
                    b"window\0".as_ptr() as *const ::core::ffi::c_char,
                    (*new_wp).window,
                );
                event_payload_set_string(
                    ep,
                    b"new_title\0".as_ptr() as *const ::core::ffi::c_char,
                    b"%s\0".as_ptr() as *const ::core::ffi::c_char,
                    title,
                );
                events_fire(
                    b"pane-title-changed\0".as_ptr() as *const ::core::ffi::c_char,
                    ep,
                );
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
                        input = 0 as ::core::ffi::c_int;
                    }
                    _ => {}
                }
            }
            if !flags & SPAWN_DETACHED != 0 {
                cmd_find_from_winlink_pane(current, wl, new_wp, 0 as ::core::ffi::c_int);
            }
            if restore_zoom != 0 {
                window_pop_zoom((*wp).window);
                server_redraw_window((*wp).window);
            } else if !flags & SPAWN_FLOATING != 0 && args_has(args, 'O' as u_char) == 0 {
                window_pop_zoom((*wp).window);
                server_redraw_window((*wp).window);
            }
            server_redraw_session(s);
            if args_has(args, 'M' as u_char) != 0 && is_floating != 0 {
                (*tc).tty.mouse_last_pane = (*new_wp).id.get() as ::core::ffi::c_int;
                (*tc).tty.mouse_drag_update = Some(
                    cmd_split_window_mouse_resize
                        as unsafe extern "C" fn(*mut client, *mut mouse_event) -> (),
                )
                    as Option<unsafe extern "C" fn(*mut client, *mut mouse_event) -> ()>;
                cmd_split_window_mouse_resize(tc, &raw mut (*event).m);
            }
            if args_has(args, 'P' as u_char) != 0 {
                template = args_get(args, 'F' as u_char);
                if template.is_null() {
                    template = SPLIT_WINDOW_TEMPLATE.as_ptr();
                }
                cp = format_single(io.core_handle(), item, template, tc, s, wl, new_wp);
                cmdq_print_c_str(item, cp);
                free(cp as *mut ::core::ffi::c_void);
            }
            cmd_find_from_winlink_pane(&raw mut fs, wl, new_wp, 0 as ::core::ffi::c_int);
            cmdq_insert_hook(
                s,
                item,
                &raw mut fs,
                b"after-split-window\0".as_ptr() as *const ::core::ffi::c_char,
            );
            if !sc.argv.is_null() {
                cmd_free_argv(sc.argc, sc.argv);
            }
            environ_free(sc.environ);
            if input != 0 {
                return cmd_retval::CMD_RETURN_WAIT;
            }
            if args_has(args, 'W' as u_char) != 0 {
                (*new_wp).wait_item = item;
                return cmd_retval::CMD_RETURN_WAIT;
            }
            return cmd_retval::CMD_RETURN_NORMAL;
        }
    }
    if !new_wp.is_null() {
        server_client_remove_pane(new_wp);
        if is_floating == 0 {
            layout_close_pane(new_wp);
        }
        window_remove_pane((*wp).window, new_wp);
    }
    if restore_zoom != 0 || !flags & SPAWN_FLOATING != 0 {
        window_pop_zoom((*wp).window);
    }
    if !sc.argv.is_null() {
        cmd_free_argv(sc.argc, sc.argv);
    }
    environ_free(sc.environ);
    return cmd_retval::CMD_RETURN_ERROR;
}
unsafe extern "C" fn cmd_split_window_mouse_resize(mut c: *mut client, mut m: *mut mouse_event) {
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut lc: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut lines: pane_lines = pane_lines::PANE_LINES_SINGLE;
    let mut sx: u_int = 0;
    let mut sy: u_int = 0;
    let mut x: ::core::ffi::c_int = 0;
    let mut y: ::core::ffi::c_int = 0;
    let mut xoff: ::core::ffi::c_int = 0;
    let mut yoff: ::core::ffi::c_int = 0;
    let mut border: ::core::ffi::c_int = 0;
    if (*c).tty.mouse_last_pane == -1 as ::core::ffi::c_int {
        return;
    }
    wp = window_pane_find_by_id(PaneId::new((*c).tty.mouse_last_pane as u_int));
    if wp.is_null() || window_pane_is_floating(wp) == 0 {
        (*c).tty.mouse_drag_update = None;
        return;
    }
    w = (*wp).window as *mut window;
    lc = (*wp).layout_cell as *mut layout_cell;
    x = (*m).x.wrapping_add((*m).ox) as ::core::ffi::c_int;
    y = (*m).y.wrapping_add((*m).oy) as ::core::ffi::c_int;
    if (*m).statusat == 0 as ::core::ffi::c_int && y >= (*m).statuslines as ::core::ffi::c_int {
        y = (y as u_int).wrapping_sub((*m).statuslines) as ::core::ffi::c_int;
    } else if (*m).statusat > 0 as ::core::ffi::c_int && y >= (*m).statusat {
        y = (*m).statusat - 1 as ::core::ffi::c_int;
    }
    lines = window_pane_get_pane_lines(wp);
    border = (lines.0 != pane_lines::PANE_LINES_NONE.0) as ::core::ffi::c_int;
    if x >= (*c).tty.mouse_drag_x as ::core::ffi::c_int {
        xoff = (*c).tty.mouse_drag_x.wrapping_add(border as u_int) as ::core::ffi::c_int;
        sx = (x as u_int)
            .wrapping_sub((*c).tty.mouse_drag_x)
            .wrapping_add(1 as u_int);
    } else {
        sx = (*c)
            .tty
            .mouse_drag_x
            .wrapping_sub(x as u_int)
            .wrapping_add(1 as u_int);
        xoff = (*c)
            .tty
            .mouse_drag_x
            .wrapping_sub(sx)
            .wrapping_add(1 as u_int) as ::core::ffi::c_int;
        if border != 0 {
            xoff += 1;
        }
    }
    if y >= (*c).tty.mouse_drag_y as ::core::ffi::c_int {
        yoff = (*c).tty.mouse_drag_y.wrapping_add(border as u_int) as ::core::ffi::c_int;
        sy = (y as u_int)
            .wrapping_sub((*c).tty.mouse_drag_y)
            .wrapping_add(1 as u_int);
    } else {
        sy = (*c)
            .tty
            .mouse_drag_y
            .wrapping_sub(y as u_int)
            .wrapping_add(1 as u_int);
        yoff = (*c)
            .tty
            .mouse_drag_y
            .wrapping_sub(sy)
            .wrapping_add(1 as u_int) as ::core::ffi::c_int;
        if border != 0 {
            yoff += 1;
        }
    }
    if border != 0 {
        if sx <= 2 as u_int {
            sx = PANE_MINIMUM as u_int;
        } else {
            sx = sx.wrapping_sub(2 as u_int);
        }
        if sy <= 2 as u_int {
            sy = PANE_MINIMUM as u_int;
        } else {
            sy = sy.wrapping_sub(2 as u_int);
        }
    }
    if sx < PANE_MINIMUM as u_int {
        sx = PANE_MINIMUM as u_int;
    }
    if sy < PANE_MINIMUM as u_int {
        sy = PANE_MINIMUM as u_int;
    }
    layout_set_size(lc, sx, sy, xoff, yoff);
    layout_fix_panes(w, ::core::ptr::null_mut::<window_pane>());
    server_redraw_window(w);
    server_redraw_window_borders(w);
}
