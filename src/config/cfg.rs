use std::ffi::{CStr, CString};

use crate::app::log::fatal;
use crate::app::server::clients as server_clients;
pub use crate::app::server_client::{client, key_event};
use crate::command::cmd::cmd_list_free;
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_parse::{
    cmd_parse_from_buffer, cmd_parse_from_file, cmd_parse_input, cmd_parse_result, cmd_parse_status,
};
use crate::command::cmd_queue::cmdq_get_callback1;
use crate::command::cmd_queue::{
    cmdq_add_format, cmdq_append, cmdq_copy_state, cmdq_free_state, cmdq_get_client,
    cmdq_get_command, cmdq_get_state, cmdq_insert_after, cmdq_new_state, cmdq_print_data,
};
use crate::control::control_notify_fmt;
use crate::mux::window::window_pane_set_mode;
use crate::platform::bytes::{ByteWriter, try_build_c_string};
use crate::platform::libc_bindings::{
    __errno_location, ENOMEM, fclose, fopen, free, memset, strerror,
};
use crate::ui::prompt_history::prompt_load_history;
use crate::ui::window_copy::{window_copy_add, window_view_mode};

pub use crate::command::arguments::args;
pub use crate::command::cmd::cmd_retval;
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::mux::session::session;
use crate::mux::session::{sessions, sessions_RB_MINMAX};
pub use crate::mux::window::window_mode_entry;
pub use crate::mux::window::{window, window_pane, winlink};

pub use crate::command::cmd_queue::cmdq_state;

unsafe extern "C" {
    unsafe fn cmdq_continue(_: *mut cmdq_item);
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
}
pub use crate::platform::libc_bindings::ENOENT;
pub use crate::platform::libc_bindings::{FILE, size_t, u_int, uint64_t};
pub const RB_NEGINF: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
pub const CMD_PARSE_QUIET: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const CMD_PARSE_PARSEONLY: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const CLIENT_CONTROL: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut cfg_client: *mut client = ::core::ptr::null_mut::<client>();
#[unsafe(no_mangle)]
pub static mut cfg_finished: ::core::ffi::c_int = 0;
/// Config load errors waiting for somewhere to be shown.
///
/// This stays one process-wide collection, exactly as the `cfg_causes` array and
/// its `cfg_ncauses` counter were: causes are produced while the config runs and
/// consumed later by whichever client or session turns up first. The list now
/// owns its messages, so its length is the only count and dropping it releases
/// both the messages and the array.
static mut CFG_CAUSES: Vec<CString> = Vec::new();
static mut cfg_item: *mut cmdq_item = ::core::ptr::null_mut::<cmdq_item>();
#[unsafe(no_mangle)]
pub static mut cfg_quiet: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut cfg_files: *mut *mut ::core::ffi::c_char =
    ::core::ptr::null_mut::<*mut ::core::ffi::c_char>();
#[unsafe(no_mangle)]
pub static mut cfg_nfiles: u_int = 0;
unsafe extern "C" fn cfg_client_done(
    _item: *mut cmdq_item,
    _data: *mut ::core::ffi::c_void,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    if cfg_finished == 0 {
        return cmd_retval::CMD_RETURN_WAIT;
    }
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe extern "C" fn cfg_done(
    _item: *mut cmdq_item,
    _data: *mut ::core::ffi::c_void,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    if cfg_finished != 0 {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    cfg_finished = 1 as ::core::ffi::c_int;
    cfg_show_causes(::core::ptr::null_mut::<session>());
    if !cfg_item.is_null() {
        cmdq_continue(cfg_item);
    }
    prompt_load_history();
    return cmd_retval::CMD_RETURN_NORMAL;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn start_cfg() {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut i: u_int = 0;
    let mut flags: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    c = server_clients.tqh_first;
    cfg_client = c;
    if !c.is_null() {
        cfg_item = cmdq_get_callback1(
            b"cfg_client_done\0".as_ptr() as *const ::core::ffi::c_char,
            Some(
                cfg_client_done
                    as unsafe extern "C" fn(
                        *mut cmdq_item,
                        *mut ::core::ffi::c_void,
                        &mut crate::app::driver::IoContext<'_>,
                    ) -> cmd_retval,
            ),
            ::core::ptr::null_mut::<::core::ffi::c_void>(),
        );
        cmdq_append(c, cfg_item);
    }
    if cfg_quiet != 0 {
        flags = CMD_PARSE_QUIET;
    }
    i = 0 as u_int;
    while i < cfg_nfiles {
        load_cfg(
            *cfg_files.offset(i as isize),
            c,
            ::core::ptr::null_mut::<cmdq_item>(),
            ::core::ptr::null_mut::<cmd_find_state>(),
            flags,
            ::core::ptr::null_mut::<*mut cmdq_item>(),
        );
        i = i.wrapping_add(1);
    }
    cmdq_append(
        ::core::ptr::null_mut::<client>(),
        cmdq_get_callback1(
            b"cfg_done\0".as_ptr() as *const ::core::ffi::c_char,
            Some(
                cfg_done
                    as unsafe extern "C" fn(
                        *mut cmdq_item,
                        *mut ::core::ffi::c_void,
                        &mut crate::app::driver::IoContext<'_>,
                    ) -> cmd_retval,
            ),
            ::core::ptr::null_mut::<::core::ffi::c_void>(),
        ),
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn load_cfg(
    mut path: *const ::core::ffi::c_char,
    mut c: *mut client,
    mut item: *mut cmdq_item,
    mut current: *mut cmd_find_state,
    mut flags: ::core::ffi::c_int,
    mut new_item: *mut *mut cmdq_item,
) -> ::core::ffi::c_int {
    let mut f: *mut FILE = ::core::ptr::null_mut::<FILE>();
    let mut pi: cmd_parse_input = cmd_parse_input {
        flags: 0,
        file: ::core::ptr::null::<::core::ffi::c_char>(),
        line: 0,
        item: ::core::ptr::null_mut::<cmdq_item>(),
        c: ::core::ptr::null_mut::<client>(),
        fs: cmd_find_state {
            flags: 0,
            current: ::core::ptr::null_mut::<cmd_find_state>(),
            s: ::core::ptr::null_mut::<session>(),
            wl: ::core::ptr::null_mut::<winlink>(),
            w: ::core::ptr::null_mut::<window>(),
            wp: ::core::ptr::null_mut::<window_pane>(),
            idx: 0,
        },
    };
    let mut pr: *mut cmd_parse_result = ::core::ptr::null_mut::<cmd_parse_result>();
    let mut new_item0: *mut cmdq_item = ::core::ptr::null_mut::<cmdq_item>();
    let mut state: *mut cmdq_state = ::core::ptr::null_mut::<cmdq_state>();
    if !new_item.is_null() {
        *new_item = ::core::ptr::null_mut::<cmdq_item>();
    }
    log_debug(b"loading %s\0".as_ptr() as *const ::core::ffi::c_char, path);
    f = fopen(path, b"rb\0".as_ptr() as *const ::core::ffi::c_char);
    if f.is_null() {
        if *__errno_location() == ENOENT && flags & CMD_PARSE_QUIET != 0 {
            return 0 as ::core::ffi::c_int;
        }
        // `errno` is read before the message is built, so an allocation on the
        // way cannot overwrite the reason `fopen` left behind.
        let reason = strerror(*__errno_location());
        cfg_add_cause(|cause| {
            cause.c_str(path);
            cause.bytes(b": ");
            cause.c_str(reason);
        });
        return -1 as ::core::ffi::c_int;
    }
    memset(
        &raw mut pi as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        ::core::mem::size_of::<cmd_parse_input>(),
    );
    pi.flags = flags;
    pi.file = path;
    pi.line = 1 as u_int;
    pi.item = item;
    pi.c = c as *mut client;
    pr = cmd_parse_from_file(f, &raw mut pi);
    fclose(f);
    if (*pr).status.0 == cmd_parse_status::CMD_PARSE_ERROR.0 {
        cfg_add_cause(|cause| cause.c_str((*pr).error));
        free((*pr).error as *mut ::core::ffi::c_void);
        return -1 as ::core::ffi::c_int;
    }
    if flags & CMD_PARSE_PARSEONLY != 0 {
        cmd_list_free((*pr).cmdlist);
        return 0 as ::core::ffi::c_int;
    }
    if !item.is_null() {
        state = cmdq_copy_state(cmdq_get_state(item), current);
    } else {
        state = cmdq_new_state(
            ::core::ptr::null_mut::<cmd_find_state>(),
            ::core::ptr::null_mut::<key_event>(),
            0 as ::core::ffi::c_int,
        );
    }
    cmdq_add_format(
        state,
        b"current_file\0".as_ptr() as *const ::core::ffi::c_char,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        pi.file,
    );
    new_item0 = cmdq_get_command((*pr).cmdlist, state);
    if !item.is_null() {
        new_item0 = cmdq_insert_after(item, new_item0);
    } else {
        new_item0 = cmdq_append(::core::ptr::null_mut::<client>(), new_item0);
    }
    cmd_list_free((*pr).cmdlist);
    cmdq_free_state(state);
    if !new_item.is_null() {
        *new_item = new_item0;
    }
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn load_cfg_from_buffer(
    mut buf: *const ::core::ffi::c_void,
    mut len: size_t,
    mut path: *const ::core::ffi::c_char,
    mut c: *mut client,
    mut item: *mut cmdq_item,
    mut current: *mut cmd_find_state,
    mut flags: ::core::ffi::c_int,
    mut new_item: *mut *mut cmdq_item,
) -> ::core::ffi::c_int {
    let mut pi: cmd_parse_input = cmd_parse_input {
        flags: 0,
        file: ::core::ptr::null::<::core::ffi::c_char>(),
        line: 0,
        item: ::core::ptr::null_mut::<cmdq_item>(),
        c: ::core::ptr::null_mut::<client>(),
        fs: cmd_find_state {
            flags: 0,
            current: ::core::ptr::null_mut::<cmd_find_state>(),
            s: ::core::ptr::null_mut::<session>(),
            wl: ::core::ptr::null_mut::<winlink>(),
            w: ::core::ptr::null_mut::<window>(),
            wp: ::core::ptr::null_mut::<window_pane>(),
            idx: 0,
        },
    };
    let mut pr: *mut cmd_parse_result = ::core::ptr::null_mut::<cmd_parse_result>();
    let mut new_item0: *mut cmdq_item = ::core::ptr::null_mut::<cmdq_item>();
    let mut state: *mut cmdq_state = ::core::ptr::null_mut::<cmdq_state>();
    if !new_item.is_null() {
        *new_item = ::core::ptr::null_mut::<cmdq_item>();
    }
    log_debug(b"loading %s\0".as_ptr() as *const ::core::ffi::c_char, path);
    memset(
        &raw mut pi as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        ::core::mem::size_of::<cmd_parse_input>(),
    );
    pi.flags = flags;
    pi.file = path;
    pi.line = 1 as u_int;
    pi.item = item;
    pi.c = c as *mut client;
    pr = cmd_parse_from_buffer(buf, len, &raw mut pi);
    if (*pr).status.0 == cmd_parse_status::CMD_PARSE_ERROR.0 {
        cfg_add_cause(|cause| cause.c_str((*pr).error));
        free((*pr).error as *mut ::core::ffi::c_void);
        return -1 as ::core::ffi::c_int;
    }
    if flags & CMD_PARSE_PARSEONLY != 0 {
        cmd_list_free((*pr).cmdlist);
        return 0 as ::core::ffi::c_int;
    }
    if !item.is_null() {
        state = cmdq_copy_state(cmdq_get_state(item), current);
    } else {
        state = cmdq_new_state(
            ::core::ptr::null_mut::<cmd_find_state>(),
            ::core::ptr::null_mut::<key_event>(),
            0 as ::core::ffi::c_int,
        );
    }
    cmdq_add_format(
        state,
        b"current_file\0".as_ptr() as *const ::core::ffi::c_char,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        pi.file,
    );
    new_item0 = cmdq_get_command((*pr).cmdlist, state);
    if !item.is_null() {
        new_item0 = cmdq_insert_after(item, new_item0);
    } else {
        new_item0 = cmdq_append(::core::ptr::null_mut::<client>(), new_item0);
    }
    cmd_list_free((*pr).cmdlist);
    cmdq_free_state(state);
    if !new_item.is_null() {
        *new_item = new_item0;
    }
    return 0 as ::core::ffi::c_int;
}
/// Records one config load error to be shown later.
///
/// The whole message is assembled before it is stored, the way `xvasprintf`
/// produced it, and it ends at its first NUL because every sink below reads it
/// as a C string. A refused allocation is fatal for the same reason it was in C:
/// there is no partial cause worth keeping, and an abandoned one never enters
/// the list. Causes stay in the order they happened and are released only by the
/// code that shows them.
pub(crate) fn cfg_add_cause(build: impl FnOnce(&mut ByteWriter)) {
    let message =
        try_build_c_string(build).unwrap_or_else(|_| unsafe { fatal(c"xvasprintf".as_ptr()) });
    let cause = CString::from_vec_with_nul(message)
        .expect("try_build_c_string ends the message at its first NUL");

    unsafe {
        let causes = &mut *(&raw mut CFG_CAUSES);
        if causes.try_reserve(1).is_err() {
            // `xreallocarray(cfg_causes, cfg_ncauses, sizeof *cfg_causes)`
            // reported nmemb * sizeof(char *), the requested total for the
            // logical new cause count, not the native element or the
            // allocator reservation.
            *__errno_location() = ENOMEM;
            fatal(
                c"xreallocarray: allocating %zu bytes".as_ptr(),
                size_of::<*mut ::core::ffi::c_char>().wrapping_mul(causes.len() + 1),
            );
        }
        causes.push(cause);
    }
}

/// Sends one cause on a control client's own channel, where config errors have
/// their own notification rather than being printed as command output.
unsafe fn cfg_notify_cause(c: *mut client, cause: &CStr) {
    control_notify_fmt(c, |line| {
        line.bytes(b"%config-error ");
        line.bytes(cause.to_bytes());
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn cfg_print_causes(mut item: *mut cmdq_item) {
    let c: *mut client = cmdq_get_client(item);
    let to_control = !c.is_null() && (*c).flags & CLIENT_CONTROL as uint64_t != 0;

    // Taking the list hands every message to this loop, so they are all released
    // once it ends whether or not a sink kept anything.
    for cause in ::core::mem::take(&mut *(&raw mut CFG_CAUSES)) {
        if to_control {
            cfg_notify_cause(c, &cause);
        } else {
            cmdq_print_data(item, cause.to_bytes());
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cfg_show_causes(mut s: *mut session) {
    let c: *mut client = server_clients.tqh_first;
    if (*(&raw const CFG_CAUSES)).is_empty() {
        return;
    }

    if !c.is_null() && (*c).flags & CLIENT_CONTROL as uint64_t != 0 {
        for cause in ::core::mem::take(&mut *(&raw mut CFG_CAUSES)) {
            cfg_notify_cause(c, &cause);
        }
        return;
    }

    // Without a control client the causes go into a view mode pane, which needs
    // a session someone is actually looking at. Until one turns up nothing is
    // shown and nothing is discarded, so a later attach still sees them.
    if s.is_null() {
        if !c.is_null() && !(*c).session.is_null() {
            s = (*c).session;
        } else {
            s = sessions_RB_MINMAX(&raw mut sessions, RB_NEGINF);
        }
    }
    if s.is_null() || (*s).attached == 0 as u_int {
        return;
    }

    let wp: *mut window_pane = (*(*(*s).curw).window).active;
    let wme: *mut window_mode_entry = (*wp).modes.tqh_first;
    if wme.is_null() || (*wme).mode != &raw const window_view_mode {
        window_pane_set_mode(
            wp,
            ::core::ptr::null_mut::<window_pane>(),
            &raw const window_view_mode,
            ::core::ptr::null_mut::<cmdq_item>(),
            ::core::ptr::null_mut::<cmd_find_state>(),
            ::core::ptr::null_mut::<args>(),
        );
    }
    for cause in ::core::mem::take(&mut *(&raw mut CFG_CAUSES)) {
        window_copy_add(wp, 0 as ::core::ffi::c_int, |line| {
            line.bytes(cause.to_bytes())
        });
    }
}

#[cfg(test)]
#[path = "cfg_tests.rs"]
mod cfg_tests;
