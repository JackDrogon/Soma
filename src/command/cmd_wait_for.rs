pub use crate::app::server_client::client;
use crate::platform::libc_bindings::free;
use std::collections::BTreeMap;
use std::ffi::CStr;
use std::mem;
use std::ptr;

use bstr::BString;

use crate::command::arguments::Args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command, cmd_get_args};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{
    cmdq_continue, cmdq_error_fmt, cmdq_get_client, cmdq_print_c_str, cmdq_print_fmt,
};
use crate::format::{format_create_no_jobs, format_free, format_true_bytes};

pub use crate::events::events_sink;
use crate::events::hooks::hooks_valid_event_name;
pub use crate::events::payload::event_payload;
use crate::events::{events_add_sink, events_remove_sink};

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::cmd_entry_flag;

use crate::platform::bytes::build_c_string_or_fatal;
use crate::platform::xmalloc::{xcalloc, xmemdup};
pub struct wait_channel {
    pub name: BString,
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

static mut WAIT_CHANNELS: BTreeMap<BString, *mut wait_channel> = BTreeMap::new();

unsafe fn cmd_wait_for_add(name: &[u8]) -> *mut wait_channel {
    let channel = Box::new(wait_channel {
        name: BString::from(name),
        locked: 0,
        woken: 0,
        waiters: mem::zeroed(),
        lockers: mem::zeroed(),
    });
    let wc = Box::into_raw(channel);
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
    let _ = (*(&raw mut WAIT_CHANNELS)).insert(
        (*wc)
            .name
            .clone(),
        wc,
    );
    crate::log_debug!("add wait channel {}", crate::app::log::LogBytes::new(name));
    return wc;
}
unsafe fn cmd_wait_for_remove(mut wc: *mut wait_channel) {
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
    crate::log_debug!("remove wait channel {}", crate::app::log::LogBytes::new(&(*wc).name));
    let _ = (*(&raw mut WAIT_CHANNELS)).remove(&(*wc).name);
    drop(Box::from_raw(wc));
}
unsafe fn cmd_wait_for_remove_empty(mut wc: *mut wait_channel) {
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
    crate::log_debug!("remove empty wait channel {}", crate::app::log::LogBytes::new(&(*wc).name));
    let _ = (*(&raw mut WAIT_CHANNELS)).remove(&(*wc).name);
    drop(Box::from_raw(wc));
}
unsafe fn cmd_wait_for_item_client_name(mut item: *mut cmdq_item) -> *const ::core::ffi::c_char {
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
unsafe fn cmd_wait_for_client_name(mut wei: *mut wait_event_item) -> *const ::core::ffi::c_char {
    return cmd_wait_for_item_client_name((*wei).item);
}
unsafe fn cmd_wait_for_exec(
    command: &Command,
    item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let args: *mut Args = cmd_get_args((command as *const Command).cast_mut());
    let arguments = &*args;
    let name = arguments
        .string(0)
        .expect("wait-for requires one name");
    let mut wc: *mut wait_channel = ptr::null_mut();
    if arguments.flag_count(b'E') != 0 {
        return cmd_wait_for_event(item, name, arguments, io);
    }
    wc = match (*(&raw mut WAIT_CHANNELS)).get::<[u8]>(name) {
        Some(&channel) => channel,
        None => ptr::null_mut(),
    };
    if arguments.flag_count(b'l') != 0 {
        return cmd_wait_for_list(item, wc, io);
    }
    if arguments.flag_count(b'w') != 0 {
        return cmd_wait_for_wake(item, arguments, wc);
    }
    if arguments.flag_count(b'S') != 0 {
        return cmd_wait_for_signal(item, name, wc);
    }
    if arguments.flag_count(b'L') != 0 {
        return cmd_wait_for_lock(item, name, wc);
    }
    if arguments.flag_count(b'U') != 0 {
        return cmd_wait_for_unlock(item, name, wc);
    }
    return cmd_wait_for_wait(item, name, wc);
}
unsafe fn cmd_wait_for_event_print(mut wei: *mut wait_event_item, mut ep: *mut event_payload) {
    (&*ep).visit_public(|key, value| {
        cmdq_print_fmt((*wei).item, |message| {
            message.bytes(key);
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
    if (*wei).verbose != 0 {
        cmd_wait_for_event_print(wei, ep);
    }
    if !(*wei)
        .filter
        .is_null()
    {
        let ft = format_create_no_jobs(cmdq_get_client((*wei).item), (*wei).item, FORMAT_NONE, 0);
        (&*ep).add_formats(ft, b"");
        let filter = CStr::from_ptr((*wei).filter).to_bytes();
        let expanded = (&mut *ft).expand(filter);
        let flag = format_true_bytes(&expanded);
        format_free(ft);
        if !flag {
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
unsafe fn cmd_wait_for_event_free(mut wei: *mut wait_event_item) {
    events_remove_sink((*wei).sink);
    free((*wei).name as *mut ::core::ffi::c_void);
    free((*wei).filter as *mut ::core::ffi::c_void);
    free(wei as *mut ::core::ffi::c_void);
}
unsafe fn cmd_wait_for_event(
    mut item: *mut cmdq_item,
    name: &[u8],
    arguments: &Args,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let mut wei: *mut wait_event_item = ptr::null_mut();
    let filter = arguments.get(b'F');
    if hooks_valid_event_name(build_c_string_or_fatal(|output| output.bytes(name)).as_ptr()) == 0 {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"invalid event: ");
            message.bytes(name);
        });
        return Err(CmdError);
    }
    if arguments.flag_count(b'l') != 0 {
        return cmd_wait_for_event_list(item, name, io);
    }
    if arguments.flag_count(b'w') != 0 {
        return cmd_wait_for_event_wake(item, name, arguments);
    }
    if cmdq_get_client(item).is_null() {
        cmdq_error_fmt(item, |message| message.bytes(b"not able to wait"));
        return Err(CmdError);
    }
    wei = xcalloc(1 as usize, size_of::<wait_event_item>()) as *mut wait_event_item;
    (*wei).item = item;
    (*wei).name = xmemdup(
        name.as_ptr()
            .cast(),
        name.len(),
    );
    (*wei).filter = match filter {
        Some(filter) => xmemdup(
            filter
                .as_ptr()
                .cast(),
            filter.len(),
        ),
        None => ptr::null_mut(),
    };
    (*wei).verbose = arguments.flag_count(b'v') as i32;
    (*wei).sink =
        events_add_sink(build_c_string_or_fatal(|output| output.bytes(name)).as_ptr(), move |name, ep| {
            cmd_wait_for_event_cb(name, ep, wei)
        });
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
    name: &[u8],
    _io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let mut wei: *mut wait_event_item = ptr::null_mut();
    wei = wait_event_items.tqh_first;
    while !wei.is_null() {
        if CStr::from_ptr((*wei).name).to_bytes() == name {
            cmdq_print_c_str(item, cmd_wait_for_client_name(wei));
        }
        wei = (*wei)
            .entry
            .tqe_next;
    }
    Ok(CmdFlow::Normal)
}
unsafe fn cmd_wait_for_event_wake(mut item: *mut cmdq_item, name: &[u8], arguments: &Args) -> CmdResult {
    let mut wei: *mut wait_event_item = ptr::null_mut();
    let mut wei1: *mut wait_event_item = ptr::null_mut();
    let client_name = arguments
        .get(b'w')
        .expect("-w has a value");
    wei = wait_event_items.tqh_first;
    while !wei.is_null() {
        wei1 = (*wei)
            .entry
            .tqe_next;
        if CStr::from_ptr((*wei).name).to_bytes() == name
            && CStr::from_ptr(cmd_wait_for_client_name(wei)).to_bytes() == client_name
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
        message.bytes(client_name);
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
unsafe fn cmd_wait_for_wake(_item: *mut cmdq_item, arguments: &Args, mut wc: *mut wait_channel) -> CmdResult {
    let mut wi: *mut wait_item = ptr::null_mut();
    let mut wi1: *mut wait_item = ptr::null_mut();
    let client_name = arguments
        .get(b'w')
        .expect("-w has a value");
    if !wc.is_null() {
        wi = (*wc)
            .waiters
            .tqh_first;
        while !wi.is_null() {
            wi1 = (*wi)
                .entry
                .tqe_next;
            let name = CStr::from_ptr(cmd_wait_for_item_client_name((*wi).item)).to_bytes();
            if name != client_name {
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
            let name = CStr::from_ptr(cmd_wait_for_item_client_name((*wi).item)).to_bytes();
            if name != client_name {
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
unsafe fn cmd_wait_for_signal(_item: *mut cmdq_item, name: &[u8], mut wc: *mut wait_channel) -> CmdResult {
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
        crate::log_debug!("signal wait channel {}, no waiters", crate::app::log::LogBytes::new(&(*wc).name));
        (*wc).woken = 1 as i32;
        return Ok(CmdFlow::Normal);
    }
    crate::log_debug!("signal wait channel {}, with waiters", crate::app::log::LogBytes::new(&(*wc).name));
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
unsafe fn cmd_wait_for_wait(mut item: *mut cmdq_item, name: &[u8], mut wc: *mut wait_channel) -> CmdResult {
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
        crate::log_debug!("wait channel {} already woken ({c:p})", crate::app::log::LogBytes::new(&(*wc).name));
        cmd_wait_for_remove(wc);
        return Ok(CmdFlow::Normal);
    }
    crate::log_debug!("wait channel {} not woken ({c:p})", crate::app::log::LogBytes::new(&(*wc).name));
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
unsafe fn cmd_wait_for_lock(mut item: *mut cmdq_item, name: &[u8], mut wc: *mut wait_channel) -> CmdResult {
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
unsafe fn cmd_wait_for_unlock(mut item: *mut cmdq_item, name: &[u8], mut wc: *mut wait_channel) -> CmdResult {
    let mut wi: *mut wait_item = ptr::null_mut();
    if wc.is_null() || (*wc).locked == 0 {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"channel ");
            message.bytes(name);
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
pub unsafe fn cmd_wait_for_flush() {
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
