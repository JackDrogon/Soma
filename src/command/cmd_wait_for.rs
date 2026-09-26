use crate::app::log::log_debug;
pub use crate::app::server_client::client;
use crate::platform::cstr_key::CStrKey;
use crate::platform::libc_bindings::{free, strcmp};
use std::collections::BTreeMap;

use crate::command::arguments::Args;
use crate::command::arguments::{args_get, args_has, args_string};
use crate::command::cmd::cmd_get_args;
pub use crate::command::cmd::{cmd, cmd_retval};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{
    cmdq_continue, cmdq_error_fmt, cmdq_get_client, cmdq_print_c_str, cmdq_print_fmt,
};
pub use crate::format::format_tree;
use crate::format::{format_create_no_jobs, format_expand, format_free, format_true};

pub use crate::events::events_sink;
use crate::events::hooks::hooks_valid_event_name;
pub use crate::events::payload::event_payload;
use crate::events::payload::{event_payload_add_formats, event_payload_visit_public};
use crate::events::{events_add_sink, events_remove_sink};

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::cmd_entry_flag;

pub use crate::platform::libc_bindings::{size_t, u_char, u_int};
use crate::platform::xmalloc::{xcalloc, xmalloc, xstrdup};
#[derive(Copy, Clone)]
#[repr(C)]
pub struct wait_channel {
    pub name: *const ::core::ffi::c_char,
    pub locked: ::core::ffi::c_int,
    pub woken: ::core::ffi::c_int,
    pub waiters: C2Rust_Unnamed_38,
    pub lockers: C2Rust_Unnamed_36,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_36 {
    pub tqh_first: *mut wait_item,
    pub tqh_last: *mut *mut wait_item,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct wait_item {
    pub item: *mut cmdq_item,
    pub entry: C2Rust_Unnamed_37,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_37 {
    pub tqe_next: *mut wait_item,
    pub tqe_prev: *mut *mut wait_item,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_38 {
    pub tqh_first: *mut wait_item,
    pub tqh_last: *mut *mut wait_item,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct wait_event_item {
    pub item: *mut cmdq_item,
    pub sink: *mut events_sink,
    pub name: *mut ::core::ffi::c_char,
    pub filter: *mut ::core::ffi::c_char,
    pub verbose: ::core::ffi::c_int,
    pub entry: C2Rust_Unnamed_39,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_39 {
    pub tqe_next: *mut wait_event_item,
    pub tqe_prev: *mut *mut wait_event_item,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_40 {
    pub tqh_first: *mut wait_event_item,
    pub tqh_last: *mut *mut wait_event_item,
}
pub const FORMAT_NOJOBS: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const FORMAT_NONE: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
use crate::command::cmd::{CmdEntryFlags, legacy_exec};
pub static cmd_wait_for_entry: cmd_entry = cmd_entry {
    name: c"wait-for",
    alias: Some(c"wait"),
    args: args_parse {
        template: c"EF:LSUlvw:",
        lower: 1,
        upper: 1,
        cb: None,
    },
    usage: c"[-ELSUlv] [-F format] [-w waiter] name",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag::NONE,
    flags: CmdEntryFlags::empty(),
    exec: legacy_exec!(cmd_wait_for_exec),
};
static mut wait_event_items: C2Rust_Unnamed_40 = C2Rust_Unnamed_40 {
    tqh_first: ::core::ptr::null_mut::<wait_event_item>(),
    tqh_last: ::core::ptr::null_mut::<*mut wait_event_item>(),
};

static mut WAIT_CHANNELS: BTreeMap<CStrKey, *mut wait_channel> = BTreeMap::new();
unsafe extern "C" fn cmd_wait_for_add(mut name: *const ::core::ffi::c_char) -> *mut wait_channel {
    let mut wc: *mut wait_channel = ::core::ptr::null_mut::<wait_channel>();
    wc = xmalloc(::core::mem::size_of::<wait_channel>()) as *mut wait_channel;
    (*wc).name = xstrdup(name);
    (*wc).locked = 0 as ::core::ffi::c_int;
    (*wc).woken = 0 as ::core::ffi::c_int;
    (*wc)
        .waiters
        .tqh_first = ::core::ptr::null_mut::<wait_item>();
    (*wc)
        .waiters
        .tqh_last = &raw mut (*wc)
        .waiters
        .tqh_first;
    (*wc)
        .lockers
        .tqh_first = ::core::ptr::null_mut::<wait_item>();
    (*wc)
        .lockers
        .tqh_last = &raw mut (*wc)
        .lockers
        .tqh_first;
    let _ = (*(&raw mut WAIT_CHANNELS)).insert(CStrKey((*wc).name), wc);
    log_debug(b"add wait channel %s\0".as_ptr() as *const ::core::ffi::c_char, (*wc).name);
    return wc;
}
unsafe extern "C" fn cmd_wait_for_remove(mut wc: *mut wait_channel) {
    if (*wc).locked != 0 {
        return;
    }
    if !(*wc)
        .waiters
        .tqh_first
        .is_null()
        || (*wc).woken == 0
    {
        return;
    }
    log_debug(b"remove wait channel %s\0".as_ptr() as *const ::core::ffi::c_char, (*wc).name);
    let _ = (*(&raw mut WAIT_CHANNELS)).remove(&CStrKey((*wc).name));
    free((*wc).name as *mut ::core::ffi::c_void);
    free(wc as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn cmd_wait_for_remove_empty(mut wc: *mut wait_channel) {
    if (*wc).locked != 0 || (*wc).woken != 0 {
        return;
    }
    if !(*wc)
        .waiters
        .tqh_first
        .is_null()
        || !(*wc)
            .lockers
            .tqh_first
            .is_null()
    {
        return;
    }
    log_debug(b"remove empty wait channel %s\0".as_ptr() as *const ::core::ffi::c_char, (*wc).name);
    let _ = (*(&raw mut WAIT_CHANNELS)).remove(&CStrKey((*wc).name));
    free((*wc).name as *mut ::core::ffi::c_void);
    free(wc as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn cmd_wait_for_item_client_name(mut item: *mut cmdq_item) -> *const ::core::ffi::c_char {
    let mut c: *mut client = cmdq_get_client(item);
    if c.is_null()
        || (*c)
            .name
            .is_null()
    {
        return b"\0".as_ptr() as *const ::core::ffi::c_char;
    }
    return (*c).name;
}
unsafe extern "C" fn cmd_wait_for_client_name(mut wei: *mut wait_event_item) -> *const ::core::ffi::c_char {
    return cmd_wait_for_item_client_name((*wei).item);
}
unsafe extern "C" fn cmd_wait_for_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut Args = cmd_get_args(self_0);
    let mut name: *const ::core::ffi::c_char = args_string(args, 0 as u_int);
    let mut wc: *mut wait_channel = ::core::ptr::null_mut::<wait_channel>();
    if args_has(args, 'E' as u_char) != 0 {
        return cmd_wait_for_event(item, name, args, io);
    }
    wc = (*(&raw mut WAIT_CHANNELS))
        .get(&CStrKey(name))
        .copied()
        .unwrap_or(::core::ptr::null_mut::<wait_channel>());
    if args_has(args, 'l' as u_char) != 0 {
        return cmd_wait_for_list(item, wc, io);
    }
    if args_has(args, 'w' as u_char) != 0 {
        return cmd_wait_for_wake(item, name, args, wc);
    }
    if args_has(args, 'S' as u_char) != 0 {
        return cmd_wait_for_signal(item, name, wc);
    }
    if args_has(args, 'L' as u_char) != 0 {
        return cmd_wait_for_lock(item, name, wc);
    }
    if args_has(args, 'U' as u_char) != 0 {
        return cmd_wait_for_unlock(item, name, wc);
    }
    return cmd_wait_for_wait(item, name, wc);
}
unsafe extern "C" fn cmd_wait_for_event_print(mut wei: *mut wait_event_item, mut ep: *mut event_payload) {
    event_payload_visit_public(ep, |key, value| {
        cmdq_print_fmt((*wei).item, |message| {
            message.bytes(key.to_bytes());
            message.bytes(b"=");
            message.bytes(value);
        });
    });
}
unsafe fn cmd_wait_for_event_cb(
    _name: *const ::core::ffi::c_char,
    mut ep: *mut event_payload,
    mut item_data: *mut ::core::ffi::c_void,
) {
    let mut wei: *mut wait_event_item = item_data as *mut wait_event_item;
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut flag: ::core::ffi::c_int = 0;
    if (*wei).verbose != 0 {
        cmd_wait_for_event_print(wei, ep);
    }
    if !(*wei)
        .filter
        .is_null()
    {
        ft = format_create_no_jobs(cmdq_get_client((*wei).item), (*wei).item, FORMAT_NONE, 0);
        event_payload_add_formats(ep, ft, ::core::ptr::null::<::core::ffi::c_char>());
        expanded = format_expand(ft, (*wei).filter);
        flag = format_true(expanded);
        free(expanded as *mut ::core::ffi::c_void);
        format_free(ft);
        if flag == 0 {
            return;
        }
    }
    if !(*wei)
        .entry
        .tqe_next
        .is_null()
    {
        (*(*wei)
            .entry
            .tqe_next)
            .entry
            .tqe_prev = (*wei)
            .entry
            .tqe_prev;
    } else {
        wait_event_items.tqh_last = (*wei)
            .entry
            .tqe_prev;
    }
    *(*wei)
        .entry
        .tqe_prev = (*wei)
        .entry
        .tqe_next;
    cmdq_continue((*wei).item);
    cmd_wait_for_event_free(wei);
}
unsafe extern "C" fn cmd_wait_for_event_free(mut wei: *mut wait_event_item) {
    events_remove_sink((*wei).sink);
    free((*wei).name as *mut ::core::ffi::c_void);
    free((*wei).filter as *mut ::core::ffi::c_void);
    free(wei as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn cmd_wait_for_event(
    mut item: *mut cmdq_item,
    mut name: *const ::core::ffi::c_char,
    mut args: *mut Args,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut wei: *mut wait_event_item = ::core::ptr::null_mut::<wait_event_item>();
    let mut filter: *const ::core::ffi::c_char = args_get(args, 'F' as u_char);
    if hooks_valid_event_name(name) == 0 {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"invalid event: ");
            message.c_str(name);
        });
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if args_has(args, 'l' as u_char) != 0 {
        return cmd_wait_for_event_list(item, name, io);
    }
    if args_has(args, 'w' as u_char) != 0 {
        return cmd_wait_for_event_wake(item, name, args);
    }
    if cmdq_get_client(item).is_null() {
        cmdq_error_fmt(item, |message| message.bytes(b"not able to wait"));
        return cmd_retval::CMD_RETURN_ERROR;
    }
    wei = xcalloc(1 as size_t, ::core::mem::size_of::<wait_event_item>()) as *mut wait_event_item;
    (*wei).item = item;
    (*wei).name = xstrdup(name);
    (*wei).filter = if !filter.is_null() {
        xstrdup(filter)
    } else {
        ::core::ptr::null_mut::<::core::ffi::c_char>()
    };
    (*wei).verbose = args_has(args, 'v' as u_char);
    (*wei).sink = events_add_sink(name, Some(cmd_wait_for_event_cb), wei as *mut ::core::ffi::c_void);
    (*wei)
        .entry
        .tqe_next = ::core::ptr::null_mut::<wait_event_item>();
    (*wei)
        .entry
        .tqe_prev = wait_event_items.tqh_last;
    *wait_event_items.tqh_last = wei;
    wait_event_items.tqh_last = &raw mut (*wei)
        .entry
        .tqe_next;
    return cmd_retval::CMD_RETURN_WAIT;
}
unsafe extern "C" fn cmd_wait_for_event_list(
    mut item: *mut cmdq_item,
    mut name: *const ::core::ffi::c_char,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut wei: *mut wait_event_item = ::core::ptr::null_mut::<wait_event_item>();
    wei = wait_event_items.tqh_first;
    while !wei.is_null() {
        if strcmp((*wei).name, name) == 0 as ::core::ffi::c_int {
            cmdq_print_c_str(item, cmd_wait_for_client_name(wei));
        }
        wei = (*wei)
            .entry
            .tqe_next;
    }
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe extern "C" fn cmd_wait_for_event_wake(
    mut item: *mut cmdq_item,
    mut name: *const ::core::ffi::c_char,
    mut args: *mut Args,
) -> cmd_retval {
    let mut wei: *mut wait_event_item = ::core::ptr::null_mut::<wait_event_item>();
    let mut wei1: *mut wait_event_item = ::core::ptr::null_mut::<wait_event_item>();
    let mut client_name: *const ::core::ffi::c_char = args_get(args, 'w' as u_char);
    wei = wait_event_items.tqh_first;
    while !wei.is_null() && {
        wei1 = (*wei)
            .entry
            .tqe_next;
        1 as ::core::ffi::c_int != 0
    } {
        if strcmp((*wei).name, name) == 0 as ::core::ffi::c_int {
            if strcmp(cmd_wait_for_client_name(wei), client_name) == 0 as ::core::ffi::c_int {
                if !(*wei)
                    .entry
                    .tqe_next
                    .is_null()
                {
                    (*(*wei)
                        .entry
                        .tqe_next)
                        .entry
                        .tqe_prev = (*wei)
                        .entry
                        .tqe_prev;
                } else {
                    wait_event_items.tqh_last = (*wei)
                        .entry
                        .tqe_prev;
                }
                *(*wei)
                    .entry
                    .tqe_prev = (*wei)
                    .entry
                    .tqe_next;
                cmdq_continue((*wei).item);
                cmd_wait_for_event_free(wei);
                return cmd_retval::CMD_RETURN_NORMAL;
            }
        }
        wei = wei1;
    }
    cmdq_error_fmt(item, |message| {
        message.bytes(b"waiter ");
        message.c_str(client_name);
        message.bytes(b" not found");
    });
    return cmd_retval::CMD_RETURN_ERROR;
}
unsafe extern "C" fn cmd_wait_for_list(
    mut item: *mut cmdq_item,
    mut wc: *mut wait_channel,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut wi: *mut wait_item = ::core::ptr::null_mut::<wait_item>();
    if wc.is_null() {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    wi = (*wc)
        .waiters
        .tqh_first;
    while !wi.is_null() {
        cmdq_print_c_str(item, cmd_wait_for_item_client_name((*wi).item));
        wi = (*wi)
            .entry
            .tqe_next;
    }
    wi = (*wc)
        .lockers
        .tqh_first;
    while !wi.is_null() {
        cmdq_print_c_str(item, cmd_wait_for_item_client_name((*wi).item));
        wi = (*wi)
            .entry
            .tqe_next;
    }
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe extern "C" fn cmd_wait_for_wake(
    _item: *mut cmdq_item,
    mut name: *const ::core::ffi::c_char,
    mut args: *mut Args,
    mut wc: *mut wait_channel,
) -> cmd_retval {
    let mut wi: *mut wait_item = ::core::ptr::null_mut::<wait_item>();
    let mut wi1: *mut wait_item = ::core::ptr::null_mut::<wait_item>();
    let mut client_name: *const ::core::ffi::c_char = args_get(args, 'w' as u_char);
    if !wc.is_null() {
        wi = (*wc)
            .waiters
            .tqh_first;
        while !wi.is_null() && {
            wi1 = (*wi)
                .entry
                .tqe_next;
            1 as ::core::ffi::c_int != 0
        } {
            name = cmd_wait_for_item_client_name((*wi).item);
            if strcmp(name, client_name) != 0 as ::core::ffi::c_int {
                wi = wi1;
            } else {
                cmdq_continue((*wi).item);
                if !(*wi)
                    .entry
                    .tqe_next
                    .is_null()
                {
                    (*(*wi)
                        .entry
                        .tqe_next)
                        .entry
                        .tqe_prev = (*wi)
                        .entry
                        .tqe_prev;
                } else {
                    (*wc)
                        .waiters
                        .tqh_last = (*wi)
                        .entry
                        .tqe_prev;
                }
                *(*wi)
                    .entry
                    .tqe_prev = (*wi)
                    .entry
                    .tqe_next;
                free(wi as *mut ::core::ffi::c_void);
                cmd_wait_for_remove_empty(wc);
                return cmd_retval::CMD_RETURN_NORMAL;
            }
        }
        wi = (*wc)
            .lockers
            .tqh_first;
        while !wi.is_null() && {
            wi1 = (*wi)
                .entry
                .tqe_next;
            1 as ::core::ffi::c_int != 0
        } {
            name = cmd_wait_for_item_client_name((*wi).item);
            if strcmp(name, client_name) != 0 as ::core::ffi::c_int {
                wi = wi1;
            } else {
                cmdq_continue((*wi).item);
                if !(*wi)
                    .entry
                    .tqe_next
                    .is_null()
                {
                    (*(*wi)
                        .entry
                        .tqe_next)
                        .entry
                        .tqe_prev = (*wi)
                        .entry
                        .tqe_prev;
                } else {
                    (*wc)
                        .lockers
                        .tqh_last = (*wi)
                        .entry
                        .tqe_prev;
                }
                *(*wi)
                    .entry
                    .tqe_prev = (*wi)
                    .entry
                    .tqe_next;
                free(wi as *mut ::core::ffi::c_void);
                cmd_wait_for_remove_empty(wc);
                return cmd_retval::CMD_RETURN_NORMAL;
            }
        }
    }
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe extern "C" fn cmd_wait_for_signal(
    _item: *mut cmdq_item,
    mut name: *const ::core::ffi::c_char,
    mut wc: *mut wait_channel,
) -> cmd_retval {
    let mut wi: *mut wait_item = ::core::ptr::null_mut::<wait_item>();
    let mut wi1: *mut wait_item = ::core::ptr::null_mut::<wait_item>();
    if wc.is_null() {
        wc = cmd_wait_for_add(name);
    }
    if (*wc)
        .waiters
        .tqh_first
        .is_null()
        && (*wc).woken == 0
    {
        log_debug(b"signal wait channel %s, no waiters\0".as_ptr() as *const ::core::ffi::c_char, (*wc).name);
        (*wc).woken = 1 as ::core::ffi::c_int;
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    log_debug(b"signal wait channel %s, with waiters\0".as_ptr() as *const ::core::ffi::c_char, (*wc).name);
    wi = (*wc)
        .waiters
        .tqh_first;
    while !wi.is_null() && {
        wi1 = (*wi)
            .entry
            .tqe_next;
        1 as ::core::ffi::c_int != 0
    } {
        cmdq_continue((*wi).item);
        if !(*wi)
            .entry
            .tqe_next
            .is_null()
        {
            (*(*wi)
                .entry
                .tqe_next)
                .entry
                .tqe_prev = (*wi)
                .entry
                .tqe_prev;
        } else {
            (*wc)
                .waiters
                .tqh_last = (*wi)
                .entry
                .tqe_prev;
        }
        *(*wi)
            .entry
            .tqe_prev = (*wi)
            .entry
            .tqe_next;
        free(wi as *mut ::core::ffi::c_void);
        wi = wi1;
    }
    cmd_wait_for_remove(wc);
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe extern "C" fn cmd_wait_for_wait(
    mut item: *mut cmdq_item,
    mut name: *const ::core::ffi::c_char,
    mut wc: *mut wait_channel,
) -> cmd_retval {
    let mut c: *mut client = cmdq_get_client(item);
    let mut wi: *mut wait_item = ::core::ptr::null_mut::<wait_item>();
    if c.is_null() {
        cmdq_error_fmt(item, |message| message.bytes(b"not able to wait"));
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if wc.is_null() {
        wc = cmd_wait_for_add(name);
    }
    if (*wc).woken != 0 {
        log_debug(b"wait channel %s already woken (%p)\0".as_ptr() as *const ::core::ffi::c_char, (*wc).name, c);
        cmd_wait_for_remove(wc);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    log_debug(b"wait channel %s not woken (%p)\0".as_ptr() as *const ::core::ffi::c_char, (*wc).name, c);
    wi = xcalloc(1 as size_t, ::core::mem::size_of::<wait_item>()) as *mut wait_item;
    (*wi).item = item;
    (*wi)
        .entry
        .tqe_next = ::core::ptr::null_mut::<wait_item>();
    (*wi)
        .entry
        .tqe_prev = (*wc)
        .waiters
        .tqh_last;
    *(*wc)
        .waiters
        .tqh_last = wi;
    (*wc)
        .waiters
        .tqh_last = &raw mut (*wi)
        .entry
        .tqe_next;
    return cmd_retval::CMD_RETURN_WAIT;
}
unsafe extern "C" fn cmd_wait_for_lock(
    mut item: *mut cmdq_item,
    mut name: *const ::core::ffi::c_char,
    mut wc: *mut wait_channel,
) -> cmd_retval {
    let mut wi: *mut wait_item = ::core::ptr::null_mut::<wait_item>();
    if cmdq_get_client(item).is_null() {
        cmdq_error_fmt(item, |message| message.bytes(b"not able to lock"));
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if wc.is_null() {
        wc = cmd_wait_for_add(name);
    }
    if (*wc).locked != 0 {
        wi = xcalloc(1 as size_t, ::core::mem::size_of::<wait_item>()) as *mut wait_item;
        (*wi).item = item;
        (*wi)
            .entry
            .tqe_next = ::core::ptr::null_mut::<wait_item>();
        (*wi)
            .entry
            .tqe_prev = (*wc)
            .lockers
            .tqh_last;
        *(*wc)
            .lockers
            .tqh_last = wi;
        (*wc)
            .lockers
            .tqh_last = &raw mut (*wi)
            .entry
            .tqe_next;
        return cmd_retval::CMD_RETURN_WAIT;
    }
    (*wc).locked = 1 as ::core::ffi::c_int;
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe extern "C" fn cmd_wait_for_unlock(
    mut item: *mut cmdq_item,
    mut name: *const ::core::ffi::c_char,
    mut wc: *mut wait_channel,
) -> cmd_retval {
    let mut wi: *mut wait_item = ::core::ptr::null_mut::<wait_item>();
    if wc.is_null() || (*wc).locked == 0 {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"channel ");
            message.c_str(name);
            message.bytes(b" not locked");
        });
        return cmd_retval::CMD_RETURN_ERROR;
    }
    wi = (*wc)
        .lockers
        .tqh_first;
    if !wi.is_null() {
        cmdq_continue((*wi).item);
        if !(*wi)
            .entry
            .tqe_next
            .is_null()
        {
            (*(*wi)
                .entry
                .tqe_next)
                .entry
                .tqe_prev = (*wi)
                .entry
                .tqe_prev;
        } else {
            (*wc)
                .lockers
                .tqh_last = (*wi)
                .entry
                .tqe_prev;
        }
        *(*wi)
            .entry
            .tqe_prev = (*wi)
            .entry
            .tqe_next;
        free(wi as *mut ::core::ffi::c_void);
    } else {
        (*wc).locked = 0 as ::core::ffi::c_int;
        cmd_wait_for_remove(wc);
    }
    return cmd_retval::CMD_RETURN_NORMAL;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_wait_for_flush() {
    let mut wi: *mut wait_item = ::core::ptr::null_mut::<wait_item>();
    let mut wi1: *mut wait_item = ::core::ptr::null_mut::<wait_item>();
    let mut wei: *mut wait_event_item = ::core::ptr::null_mut::<wait_event_item>();
    let mut wei1: *mut wait_event_item = ::core::ptr::null_mut::<wait_event_item>();
    wei = wait_event_items.tqh_first;
    while !wei.is_null() && {
        wei1 = (*wei)
            .entry
            .tqe_next;
        1 as ::core::ffi::c_int != 0
    } {
        if !(*wei)
            .entry
            .tqe_next
            .is_null()
        {
            (*(*wei)
                .entry
                .tqe_next)
                .entry
                .tqe_prev = (*wei)
                .entry
                .tqe_prev;
        } else {
            wait_event_items.tqh_last = (*wei)
                .entry
                .tqe_prev;
        }
        *(*wei)
            .entry
            .tqe_prev = (*wei)
            .entry
            .tqe_next;
        cmdq_continue((*wei).item);
        cmd_wait_for_event_free(wei);
        wei = wei1;
    }
    let channels: Vec<*mut wait_channel> = (*(&raw mut WAIT_CHANNELS))
        .values()
        .copied()
        .collect();
    for wc in channels {
        wi = (*wc)
            .waiters
            .tqh_first;
        while !wi.is_null() && {
            wi1 = (*wi)
                .entry
                .tqe_next;
            1 as ::core::ffi::c_int != 0
        } {
            cmdq_continue((*wi).item);
            if !(*wi)
                .entry
                .tqe_next
                .is_null()
            {
                (*(*wi)
                    .entry
                    .tqe_next)
                    .entry
                    .tqe_prev = (*wi)
                    .entry
                    .tqe_prev;
            } else {
                (*wc)
                    .waiters
                    .tqh_last = (*wi)
                    .entry
                    .tqe_prev;
            }
            *(*wi)
                .entry
                .tqe_prev = (*wi)
                .entry
                .tqe_next;
            free(wi as *mut ::core::ffi::c_void);
            wi = wi1;
        }
        (*wc).woken = 1 as ::core::ffi::c_int;
        wi = (*wc)
            .lockers
            .tqh_first;
        while !wi.is_null() && {
            wi1 = (*wi)
                .entry
                .tqe_next;
            1 as ::core::ffi::c_int != 0
        } {
            cmdq_continue((*wi).item);
            if !(*wi)
                .entry
                .tqe_next
                .is_null()
            {
                (*(*wi)
                    .entry
                    .tqe_next)
                    .entry
                    .tqe_prev = (*wi)
                    .entry
                    .tqe_prev;
            } else {
                (*wc)
                    .lockers
                    .tqh_last = (*wi)
                    .entry
                    .tqe_prev;
            }
            *(*wi)
                .entry
                .tqe_prev = (*wi)
                .entry
                .tqe_next;
            free(wi as *mut ::core::ffi::c_void);
            wi = wi1;
        }
        (*wc).locked = 0 as ::core::ffi::c_int;
        cmd_wait_for_remove(wc);
    }
}
unsafe extern "C" fn c2rust_run_static_initializers() {
    wait_event_items = C2Rust_Unnamed_40 {
        tqh_first: ::core::ptr::null_mut::<wait_event_item>(),
        tqh_last: &raw mut wait_event_items.tqh_first,
    };
}
#[used]
#[cfg_attr(target_os = "linux", unsafe(link_section = ".init_array"))]
#[cfg_attr(target_os = "windows", unsafe(link_section = ".CRT$XIB"))]
#[cfg_attr(target_os = "macos", unsafe(link_section = "__DATA,__mod_init_func"))]
static INIT_ARRAY: [unsafe extern "C" fn(); 1] = [c2rust_run_static_initializers];
