pub use crate::app::server_client::client;
use crate::platform::cstr_key::CStrKey;
use crate::platform::libc_bindings::free;
use std::collections::BTreeMap;
use std::ffi::CStr;
use std::ptr;

use crate::command::arguments::Args;
use crate::command::arguments::{args_get, args_has, args_string};
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command, cmd_get_args};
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

use crate::platform::xmalloc::{xcalloc, xmalloc, xstrdup};
#[derive(Copy, Clone)]
#[repr(C)]
pub struct wait_channel {
    pub name: *const ::core::ffi::c_char,
    pub locked: i32,
    pub woken: i32,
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
    pub verbose: i32,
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
pub const FORMAT_NOJOBS: i32 = 0x4 as i32;
pub const FORMAT_NONE: i32 = 0 as i32;
use crate::command::cmd::CmdEntryFlags;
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
    exec: cmd_wait_for_exec,
};
static mut wait_event_items: C2Rust_Unnamed_40 = C2Rust_Unnamed_40 {
    tqh_first: ptr::null_mut(),
    tqh_last: ptr::null_mut(),
};

static mut WAIT_CHANNELS: BTreeMap<CStrKey, *mut wait_channel> = BTreeMap::new();
unsafe extern "C" fn cmd_wait_for_add(mut name: *const ::core::ffi::c_char) -> *mut wait_channel {
    let mut wc: *mut wait_channel = ptr::null_mut();
    wc = xmalloc(size_of::<wait_channel>()) as *mut wait_channel;
    (*wc).name = xstrdup(name);
    (*wc).locked = 0 as i32;
    (*wc).woken = 0 as i32;
    (*wc)
        .waiters
        .tqh_first = ptr::null_mut();
    (*wc)
        .waiters
        .tqh_last = &raw mut (*wc)
        .waiters
        .tqh_first;
    (*wc)
        .lockers
        .tqh_first = ptr::null_mut();
    (*wc)
        .lockers
        .tqh_last = &raw mut (*wc)
        .lockers
        .tqh_first;
    let _ = (*(&raw mut WAIT_CHANNELS)).insert(CStrKey((*wc).name), wc);
    crate::log_debug!("add wait channel {}", crate::app::log::LogBytes::c_str((*wc).name));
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
    crate::log_debug!("remove wait channel {}", crate::app::log::LogBytes::c_str((*wc).name));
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
    crate::log_debug!("remove empty wait channel {}", crate::app::log::LogBytes::c_str((*wc).name));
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
unsafe fn cmd_wait_for_exec(
    command: &Command,
    item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let args: *mut Args = cmd_get_args((command as *const Command).cast_mut());
    let mut name: *const ::core::ffi::c_char = args_string(args, 0 as u32);
    let mut wc: *mut wait_channel = ptr::null_mut();
    if args_has(args, 'E' as u8) != 0 {
        return cmd_wait_for_event(item, name, args, io);
    }
    wc = match (*(&raw mut WAIT_CHANNELS)).get(&CStrKey(name)) {
        Some(&channel) => channel,
        None => ptr::null_mut(),
    };
    if args_has(args, 'l' as u8) != 0 {
        return cmd_wait_for_list(item, wc, io);
    }
    if args_has(args, 'w' as u8) != 0 {
        return cmd_wait_for_wake(item, name, args, wc);
    }
    if args_has(args, 'S' as u8) != 0 {
        return cmd_wait_for_signal(item, name, wc);
    }
    if args_has(args, 'L' as u8) != 0 {
        return cmd_wait_for_lock(item, name, wc);
    }
    if args_has(args, 'U' as u8) != 0 {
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
    wei: *mut wait_event_item,
) {
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut expanded: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut flag: i32 = 0;
    if (*wei).verbose != 0 {
        cmd_wait_for_event_print(wei, ep);
    }
    if !(*wei)
        .filter
        .is_null()
    {
        ft = format_create_no_jobs(cmdq_get_client((*wei).item), (*wei).item, FORMAT_NONE, 0);
        event_payload_add_formats(ep, ft, ptr::null());
        expanded = format_expand(ft, (*wei).filter);
        flag = format_true(expanded);
        free(expanded as *mut ::core::ffi::c_void);
        format_free(ft);
        if flag == 0 {
            return;
        }
    }
    let next_event_pointer = (*wei)
        .entry
        .tqe_next;
    if !next_event_pointer.is_null() {
        let next_event = &mut *next_event_pointer;
        next_event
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
unsafe fn cmd_wait_for_event(
    mut item: *mut cmdq_item,
    mut name: *const ::core::ffi::c_char,
    mut args: *mut Args,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let mut wei: *mut wait_event_item = ptr::null_mut();
    let mut filter: *const ::core::ffi::c_char = args_get(args, b'F');
    if hooks_valid_event_name(name) == 0 {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"invalid event: ");
            message.c_str(name);
        });
        return Err(CmdError);
    }
    if args_has(args, 'l' as u8) != 0 {
        return cmd_wait_for_event_list(item, name, io);
    }
    if args_has(args, 'w' as u8) != 0 {
        return cmd_wait_for_event_wake(item, name, args);
    }
    if cmdq_get_client(item).is_null() {
        cmdq_error_fmt(item, |message| message.bytes(b"not able to wait"));
        return Err(CmdError);
    }
    wei = xcalloc(1 as usize, size_of::<wait_event_item>()) as *mut wait_event_item;
    (*wei).item = item;
    (*wei).name = xstrdup(name);
    (*wei).filter = if !filter.is_null() {
        xstrdup(filter)
    } else {
        ptr::null_mut()
    };
    (*wei).verbose = args_has(args, 'v' as u8);
    (*wei).sink = events_add_sink(name, move |name, ep| cmd_wait_for_event_cb(name, ep, wei));
    (*wei)
        .entry
        .tqe_next = ptr::null_mut();
    (*wei)
        .entry
        .tqe_prev = wait_event_items.tqh_last;
    *wait_event_items.tqh_last = wei;
    wait_event_items.tqh_last = &raw mut (*wei)
        .entry
        .tqe_next;
    Ok(CmdFlow::Wait)
}
unsafe fn cmd_wait_for_event_list(
    mut item: *mut cmdq_item,
    mut name: *const ::core::ffi::c_char,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let mut wei: *mut wait_event_item = ptr::null_mut();
    wei = wait_event_items.tqh_first;
    while !wei.is_null() {
        if CStr::from_ptr((*wei).name) == CStr::from_ptr(name) {
            cmdq_print_c_str(item, cmd_wait_for_client_name(wei));
        }
        wei = (*wei)
            .entry
            .tqe_next;
    }
    Ok(CmdFlow::Normal)
}
unsafe fn cmd_wait_for_event_wake(
    mut item: *mut cmdq_item,
    mut name: *const ::core::ffi::c_char,
    mut args: *mut Args,
) -> CmdResult {
    let mut wei: *mut wait_event_item = ptr::null_mut();
    let mut wei1: *mut wait_event_item = ptr::null_mut();
    let mut client_name: *const ::core::ffi::c_char = args_get(args, 'w' as u8);
    wei = wait_event_items.tqh_first;
    while !wei.is_null() {
        wei1 = (*wei)
            .entry
            .tqe_next;
        if CStr::from_ptr((*wei).name) == CStr::from_ptr(name)
            && CStr::from_ptr(cmd_wait_for_client_name(wei)) == CStr::from_ptr(client_name)
        {
            let next_event_pointer = (*wei)
                .entry
                .tqe_next;
            if !next_event_pointer.is_null() {
                let next_event = &mut *next_event_pointer;
                next_event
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
            return Ok(CmdFlow::Normal);
        }
        wei = wei1;
    }
    cmdq_error_fmt(item, |message| {
        message.bytes(b"waiter ");
        message.c_str(client_name);
        message.bytes(b" not found");
    });
    Err(CmdError)
}
unsafe fn cmd_wait_for_list(
    mut item: *mut cmdq_item,
    mut wc: *mut wait_channel,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let mut wi: *mut wait_item = ptr::null_mut();
    if wc.is_null() {
        return Ok(CmdFlow::Normal);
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
    Ok(CmdFlow::Normal)
}
unsafe fn cmd_wait_for_wake(
    _item: *mut cmdq_item,
    mut name: *const ::core::ffi::c_char,
    mut args: *mut Args,
    mut wc: *mut wait_channel,
) -> CmdResult {
    let mut wi: *mut wait_item = ptr::null_mut();
    let mut wi1: *mut wait_item = ptr::null_mut();
    let mut client_name: *const ::core::ffi::c_char = args_get(args, 'w' as u8);
    if !wc.is_null() {
        wi = (*wc)
            .waiters
            .tqh_first;
        while !wi.is_null() {
            wi1 = (*wi)
                .entry
                .tqe_next;
            name = cmd_wait_for_item_client_name((*wi).item);
            if CStr::from_ptr(name) != CStr::from_ptr(client_name) {
                wi = wi1;
            } else {
                cmdq_continue((*wi).item);
                let next_item_pointer = (*wi)
                    .entry
                    .tqe_next;
                if !next_item_pointer.is_null() {
                    let next_item = &mut *next_item_pointer;
                    next_item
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
                return Ok(CmdFlow::Normal);
            }
        }
        wi = (*wc)
            .lockers
            .tqh_first;
        while !wi.is_null() {
            wi1 = (*wi)
                .entry
                .tqe_next;
            name = cmd_wait_for_item_client_name((*wi).item);
            if CStr::from_ptr(name) != CStr::from_ptr(client_name) {
                wi = wi1;
            } else {
                cmdq_continue((*wi).item);
                let next_item_pointer = (*wi)
                    .entry
                    .tqe_next;
                if !next_item_pointer.is_null() {
                    let next_item = &mut *next_item_pointer;
                    next_item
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
                return Ok(CmdFlow::Normal);
            }
        }
    }
    Ok(CmdFlow::Normal)
}
unsafe fn cmd_wait_for_signal(
    _item: *mut cmdq_item,
    mut name: *const ::core::ffi::c_char,
    mut wc: *mut wait_channel,
) -> CmdResult {
    let mut wi: *mut wait_item = ptr::null_mut();
    let mut wi1: *mut wait_item = ptr::null_mut();
    if wc.is_null() {
        wc = cmd_wait_for_add(name);
    }
    if (*wc)
        .waiters
        .tqh_first
        .is_null()
        && (*wc).woken == 0
    {
        crate::log_debug!("signal wait channel {}, no waiters", crate::app::log::LogBytes::c_str((*wc).name));
        (*wc).woken = 1 as i32;
        return Ok(CmdFlow::Normal);
    }
    crate::log_debug!("signal wait channel {}, with waiters", crate::app::log::LogBytes::c_str((*wc).name));
    wi = (*wc)
        .waiters
        .tqh_first;
    while !wi.is_null() {
        wi1 = (*wi)
            .entry
            .tqe_next;
        cmdq_continue((*wi).item);
        let next_item_pointer = (*wi)
            .entry
            .tqe_next;
        if !next_item_pointer.is_null() {
            let next_item = &mut *next_item_pointer;
            next_item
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
    Ok(CmdFlow::Normal)
}
unsafe fn cmd_wait_for_wait(
    mut item: *mut cmdq_item,
    mut name: *const ::core::ffi::c_char,
    mut wc: *mut wait_channel,
) -> CmdResult {
    let mut c: *mut client = cmdq_get_client(item);
    let mut wi: *mut wait_item = ptr::null_mut();
    if c.is_null() {
        cmdq_error_fmt(item, |message| message.bytes(b"not able to wait"));
        return Err(CmdError);
    }
    if wc.is_null() {
        wc = cmd_wait_for_add(name);
    }
    if (*wc).woken != 0 {
        crate::log_debug!("wait channel {} already woken ({c:p})", crate::app::log::LogBytes::c_str((*wc).name));
        cmd_wait_for_remove(wc);
        return Ok(CmdFlow::Normal);
    }
    crate::log_debug!("wait channel {} not woken ({c:p})", crate::app::log::LogBytes::c_str((*wc).name));
    wi = xcalloc(1 as usize, size_of::<wait_item>()) as *mut wait_item;
    (*wi).item = item;
    (*wi)
        .entry
        .tqe_next = ptr::null_mut();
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
    Ok(CmdFlow::Wait)
}
unsafe fn cmd_wait_for_lock(
    mut item: *mut cmdq_item,
    mut name: *const ::core::ffi::c_char,
    mut wc: *mut wait_channel,
) -> CmdResult {
    let mut wi: *mut wait_item = ptr::null_mut();
    if cmdq_get_client(item).is_null() {
        cmdq_error_fmt(item, |message| message.bytes(b"not able to lock"));
        return Err(CmdError);
    }
    if wc.is_null() {
        wc = cmd_wait_for_add(name);
    }
    if (*wc).locked != 0 {
        wi = xcalloc(1 as usize, size_of::<wait_item>()) as *mut wait_item;
        (*wi).item = item;
        (*wi)
            .entry
            .tqe_next = ptr::null_mut();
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
        return Ok(CmdFlow::Wait);
    }
    (*wc).locked = 1 as i32;
    Ok(CmdFlow::Normal)
}
unsafe fn cmd_wait_for_unlock(
    mut item: *mut cmdq_item,
    mut name: *const ::core::ffi::c_char,
    mut wc: *mut wait_channel,
) -> CmdResult {
    let mut wi: *mut wait_item = ptr::null_mut();
    if wc.is_null() || (*wc).locked == 0 {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"channel ");
            message.c_str(name);
            message.bytes(b" not locked");
        });
        return Err(CmdError);
    }
    wi = (*wc)
        .lockers
        .tqh_first;
    if !wi.is_null() {
        cmdq_continue((*wi).item);
        let next_item_pointer = (*wi)
            .entry
            .tqe_next;
        if !next_item_pointer.is_null() {
            let next_item = &mut *next_item_pointer;
            next_item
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
        (*wc).locked = 0 as i32;
        cmd_wait_for_remove(wc);
    }
    Ok(CmdFlow::Normal)
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_wait_for_flush() {
    let mut wi: *mut wait_item = ptr::null_mut();
    let mut wi1: *mut wait_item = ptr::null_mut();
    let mut wei: *mut wait_event_item = ptr::null_mut();
    let mut wei1: *mut wait_event_item = ptr::null_mut();
    wei = wait_event_items.tqh_first;
    while !wei.is_null() {
        wei1 = (*wei)
            .entry
            .tqe_next;
        let next_event_pointer = (*wei)
            .entry
            .tqe_next;
        if !next_event_pointer.is_null() {
            let next_event = &mut *next_event_pointer;
            next_event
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
        while !wi.is_null() {
            wi1 = (*wi)
                .entry
                .tqe_next;
            cmdq_continue((*wi).item);
            let next_item_pointer = (*wi)
                .entry
                .tqe_next;
            if !next_item_pointer.is_null() {
                let next_item = &mut *next_item_pointer;
                next_item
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
        (*wc).woken = 1 as i32;
        wi = (*wc)
            .lockers
            .tqh_first;
        while !wi.is_null() {
            wi1 = (*wi)
                .entry
                .tqe_next;
            cmdq_continue((*wi).item);
            let next_item_pointer = (*wi)
                .entry
                .tqe_next;
            if !next_item_pointer.is_null() {
                let next_item = &mut *next_item_pointer;
                next_item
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
        (*wc).locked = 0 as i32;
        cmd_wait_for_remove(wc);
    }
}
unsafe extern "C" fn c2rust_run_static_initializers() {
    wait_event_items = C2Rust_Unnamed_40 {
        tqh_first: ptr::null_mut(),
        tqh_last: &raw mut wait_event_items.tqh_first,
    };
}
#[used]
#[cfg_attr(target_os = "linux", unsafe(link_section = ".init_array"))]
#[cfg_attr(target_os = "windows", unsafe(link_section = ".CRT$XIB"))]
#[cfg_attr(target_os = "macos", unsafe(link_section = "__DATA,__mod_init_func"))]
static INIT_ARRAY: [unsafe extern "C" fn(); 1] = [c2rust_run_static_initializers];
