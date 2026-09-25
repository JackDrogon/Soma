use crate::app::file::file_error_fmt;
use crate::app::server::server_add_message;
pub use crate::app::server_client::{client, key_event};
use crate::app::server_client::{server_client_print, server_client_unref};
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_find::{
    cmd_find_clear_state, cmd_find_client, cmd_find_copy_state, cmd_find_from_client,
    cmd_find_valid_state,
};
use crate::config::cfg::cfg_add_cause;
use crate::config::key_string::{key_code, key_code_special, key_string_lookup_key};
use crate::control::{control_write_fmt, control_write_guard};
use crate::events::events_fire;
use crate::events::payload::{
    event_payload_create, event_payload_set_pointer, event_payload_set_string,
    event_payload_set_target,
};
use std::ffi::CStr;

use crate::app::log::fatal;
use crate::platform::bytes::{
    ByteWriter, build_c_string_or_fatal, c_string_bytes, try_build_bytes, try_build_c_string,
};
use crate::platform::libc_bindings::{free, getpwuid, getuid, memcpy, time, toupper};

pub use crate::command::arguments::args;
use crate::command::arguments::{args_first_value, args_next_value, args_value};
pub use crate::command::cmd::{cmd, cmd_list, cmd_retval};
use crate::command::cmd::{cmd_list_first, cmd_list_free};
use crate::command::cmd_find::cmd_find_target;
pub use crate::format::format_tree;
use crate::format::{
    format_add, format_add_owned, format_create_no_jobs, format_free, format_merge,
};
pub use crate::mux::session::session;
pub use crate::mux::window::{window, window_pane, winlink};
pub use crate::process::proc::tmuxpeer;
use crate::ui::status::status_message_set;

pub use crate::events::payload::event_payload;

pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::cmd_entry_flag;

unsafe extern "C" {
    pub type args_entry;
    unsafe fn xcalloc(_: size_t, _: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xstrdup(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    unsafe fn xasprintf(
        _: *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    unsafe fn xsnprintf(
        _: *mut ::core::ffi::c_char,
        _: size_t,
        _: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    unsafe fn proc_get_peer_uid(_: *mut tmuxpeer) -> uid_t;
    static mut cfg_finished: ::core::ffi::c_int;
    unsafe fn args_print(_: *mut args) -> *mut ::core::ffi::c_char;
    unsafe fn args_get(_: *mut args, _: u_char) -> *const ::core::ffi::c_char;
    unsafe fn args_first(_: *mut args, _: *mut *mut args_entry) -> u_char;
    unsafe fn args_next(_: *mut *mut args_entry) -> u_char;
    unsafe fn args_count(_: *mut args) -> u_int;
    unsafe fn args_string(_: *mut args, _: u_int) -> *const ::core::ffi::c_char;
    unsafe fn cmd_get_entry(_: *mut cmd) -> *const cmd_entry;
    unsafe fn cmd_get_args(_: *mut cmd) -> *mut args;
    unsafe fn cmd_get_group(_: *mut cmd) -> u_int;
    unsafe fn cmd_get_source(_: *mut cmd, _: *mut *const ::core::ffi::c_char, _: *mut u_int);
    unsafe fn cmd_print(_: *mut cmd) -> *mut ::core::ffi::c_char;
    unsafe fn cmd_list_next(_: *mut cmd) -> *mut cmd;
    unsafe fn utf8_sanitize(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    unsafe fn log_get_level() -> ::core::ffi::c_int;
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
    unsafe fn fatalx(_: *const ::core::ffi::c_char, ...) -> !;
}
pub use crate::platform::libc_bindings::{passwd, size_t, time_t, u_char, u_int, uid_t, uint64_t};
#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmdq_item {
    pub name: *mut ::core::ffi::c_char,
    pub queue: *mut cmdq_list,
    pub next: *mut cmdq_item,
    pub client: *mut client,
    pub target_client: *mut client,
    pub completion_client: *mut client,
    pub r#type: cmdq_type,
    pub group: u_int,
    pub number: u_int,
    pub time: time_t,
    pub flags: ::core::ffi::c_int,
    pub state: *mut cmdq_state,
    pub source: cmd_find_state,
    pub target: cmd_find_state,
    pub cmdlist: *mut cmd_list,
    pub cmd: *mut cmd,
    pub cb: cmdq_cb,
    pub data: *mut ::core::ffi::c_void,
    pub entry: C2Rust_Unnamed_29,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_29 {
    pub tqe_next: *mut cmdq_item,
    pub tqe_prev: *mut *mut cmdq_item,
}
pub type cmdq_cb = Option<
    unsafe extern "C" fn(
        *mut cmdq_item,
        *mut ::core::ffi::c_void,
        &mut crate::app::driver::IoContext<'_>,
    ) -> cmd_retval,
>;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmdq_state {
    pub references: ::core::ffi::c_int,
    pub flags: ::core::ffi::c_int,
    pub formats: *mut format_tree,
    pub event: key_event,
    pub current: cmd_find_state,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct cmdq_type(pub ::core::ffi::c_uint);
impl cmdq_type {
    pub const CMDQ_COMMAND: Self = Self(0);
    pub const CMDQ_CALLBACK: Self = Self(1);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmdq_list {
    pub item: *mut cmdq_item,
    pub list: cmdq_item_list,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmdq_item_list {
    pub tqh_first: *mut cmdq_item,
    pub tqh_last: *mut *mut cmdq_item,
}
pub const CMDQ_STATE_CONTROL: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const CMDQ_STATE_NOHOOKS: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const CMD_AFTERHOOK: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const CMD_CLIENT_CFLAG: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const CMD_CLIENT_TFLAG: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const CMD_CLIENT_CANFAIL: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const CLIENT_CONTROL: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const CLIENT_UTF8: ::core::ffi::c_int = 0x10000 as ::core::ffi::c_int;
pub const FORMAT_NONE: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const CMDQ_FIRED: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const CMDQ_WAITING: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
const CMDQ_COMPLETION_PENDING: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
unsafe extern "C" fn cmdq_name(mut c: *mut client) -> *const ::core::ffi::c_char {
    static mut s: [::core::ffi::c_char; 256] = [0; 256];
    if c.is_null() {
        return b"<global>\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if !(*c).name.is_null() {
        xsnprintf(
            &raw mut s as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
            b"<%s>\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).name,
        );
    } else {
        xsnprintf(
            &raw mut s as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
            b"<%p>\0".as_ptr() as *const ::core::ffi::c_char,
            c,
        );
    }
    return &raw mut s as *mut ::core::ffi::c_char;
}
unsafe extern "C" fn cmdq_get(mut c: *mut client) -> *mut cmdq_list {
    static mut global_queue: *mut cmdq_list = ::core::ptr::null_mut::<cmdq_list>();
    if c.is_null() {
        if global_queue.is_null() {
            global_queue = cmdq_new() as *mut cmdq_list;
        }
        return global_queue;
    }
    return (*c).queue;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmdq_new() -> *mut cmdq_list {
    let mut queue: *mut cmdq_list = ::core::ptr::null_mut::<cmdq_list>();
    queue = xcalloc(1 as size_t, ::core::mem::size_of::<cmdq_list>()) as *mut cmdq_list;
    (*queue).list.tqh_first = ::core::ptr::null_mut::<cmdq_item>();
    (*queue).list.tqh_last = &raw mut (*queue).list.tqh_first;
    return queue;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmdq_free(mut queue: *mut cmdq_list) {
    if !(*queue).list.tqh_first.is_null() {
        fatalx(b"queue not empty\0".as_ptr() as *const ::core::ffi::c_char);
    }
    free(queue as *mut ::core::ffi::c_void);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmdq_get_name(mut item: *mut cmdq_item) -> *const ::core::ffi::c_char {
    return (*item).name;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmdq_get_cmd(mut item: *mut cmdq_item) -> *mut cmd {
    return (*item).cmd;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmdq_get_client(mut item: *mut cmdq_item) -> *mut client {
    return (*item).client;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmdq_get_target_client(mut item: *mut cmdq_item) -> *mut client {
    return (*item).target_client;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmdq_get_state(mut item: *mut cmdq_item) -> *mut cmdq_state {
    return (*item).state;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmdq_get_target(mut item: *mut cmdq_item) -> *mut cmd_find_state {
    return &raw mut (*item).target;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmdq_get_source(mut item: *mut cmdq_item) -> *mut cmd_find_state {
    return &raw mut (*item).source;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmdq_get_event(mut item: *mut cmdq_item) -> *mut key_event {
    return &raw mut (*(*item).state).event;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmdq_get_current(mut item: *mut cmdq_item) -> *mut cmd_find_state {
    return &raw mut (*(*item).state).current;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmdq_get_flags(mut item: *mut cmdq_item) -> ::core::ffi::c_int {
    return (*(*item).state).flags;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmdq_new_state(
    mut current: *mut cmd_find_state,
    mut event: *mut key_event,
    mut flags: ::core::ffi::c_int,
) -> *mut cmdq_state {
    let mut state: *mut cmdq_state = ::core::ptr::null_mut::<cmdq_state>();
    state = xcalloc(1 as size_t, ::core::mem::size_of::<cmdq_state>()) as *mut cmdq_state;
    (*state).references = 1 as ::core::ffi::c_int;
    (*state).flags = flags;
    if !event.is_null() {
        memcpy(
            &raw mut (*state).event as *mut ::core::ffi::c_void,
            event as *const ::core::ffi::c_void,
            ::core::mem::size_of::<key_event>(),
        );
    } else {
        (*state).event.key = key_code_special::KEYC_NONE.0 as key_code;
    }
    if !current.is_null() && cmd_find_valid_state(current) != 0 {
        cmd_find_copy_state(&raw mut (*state).current, current);
    } else {
        cmd_find_clear_state(&raw mut (*state).current, 0 as ::core::ffi::c_int);
    }
    return state;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmdq_link_state(mut state: *mut cmdq_state) -> *mut cmdq_state {
    (*state).references += 1;
    return state;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmdq_copy_state(
    mut state: *mut cmdq_state,
    mut current: *mut cmd_find_state,
) -> *mut cmdq_state {
    if !current.is_null() {
        return cmdq_new_state(current, &raw mut (*state).event, (*state).flags);
    }
    return cmdq_new_state(
        &raw mut (*state).current,
        &raw mut (*state).event,
        (*state).flags,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmdq_free_state(mut state: *mut cmdq_state) {
    (*state).references -= 1;
    if (*state).references != 0 as ::core::ffi::c_int {
        return;
    }
    if !(*state).formats.is_null() {
        format_free((*state).formats);
    }
    free(state as *mut ::core::ffi::c_void);
}
/// Adds one format value to the command queue state.
///
/// The value is assembled in full before the state's tree is created, the way
/// `xvasprintf` produced it before `format_create`. A refused allocation is
/// fatal under that same diagnostic, and the abandoned value never reaches the
/// tree. Ownership of the finished string is transferred into the tree, so
/// there is no second copy and no C `free`.
pub(crate) unsafe fn cmdq_add_format(
    state: *mut cmdq_state,
    key: *const ::core::ffi::c_char,
    build: impl FnOnce(&mut ByteWriter),
) {
    let value = build_c_string_or_fatal(build);
    if (*state).formats.is_null() {
        (*state).formats = format_create_no_jobs(
            ::core::ptr::null_mut::<client>(),
            ::core::ptr::null_mut::<cmdq_item>(),
            FORMAT_NONE,
            0 as ::core::ffi::c_int,
        );
    }
    format_add_owned((*state).formats, key, value);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmdq_add_formats(mut state: *mut cmdq_state, mut ft: *mut format_tree) {
    if (*state).formats.is_null() {
        (*state).formats = format_create_no_jobs(
            ::core::ptr::null_mut::<client>(),
            ::core::ptr::null_mut::<cmdq_item>(),
            FORMAT_NONE,
            0 as ::core::ffi::c_int,
        );
    }
    format_merge((*state).formats, ft);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmdq_merge_formats(mut item: *mut cmdq_item, mut ft: *mut format_tree) {
    let mut entry: *const cmd_entry = ::core::ptr::null::<cmd_entry>();
    if !(*item).cmd.is_null() {
        entry = cmd_get_entry((*item).cmd);
        format_add(ft, c"command".as_ptr(), |value| value.c_str((*entry).name));
    }
    if !(*(*item).state).formats.is_null() {
        format_merge(ft, (*(*item).state).formats);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmdq_append(
    mut c: *mut client,
    mut item: *mut cmdq_item,
) -> *mut cmdq_item {
    let mut queue: *mut cmdq_list = cmdq_get(c);
    let mut next: *mut cmdq_item = ::core::ptr::null_mut::<cmdq_item>();
    loop {
        next = (*item).next;
        (*item).next = ::core::ptr::null_mut::<cmdq_item>();
        if !c.is_null() {
            (*c).references += 1;
        }
        (*item).client = c;
        (*item).queue = queue as *mut cmdq_list;
        (*item).entry.tqe_next = ::core::ptr::null_mut::<cmdq_item>();
        (*item).entry.tqe_prev = (*queue).list.tqh_last;
        *(*queue).list.tqh_last = item;
        (*queue).list.tqh_last = &raw mut (*item).entry.tqe_next;
        log_debug(
            b"%s %s: %s\0".as_ptr() as *const ::core::ffi::c_char,
            b"cmdq_append\0".as_ptr() as *const ::core::ffi::c_char,
            cmdq_name(c),
            (*item).name,
        );
        item = next;
        if item.is_null() {
            break;
        }
    }
    return *(*((*queue).list.tqh_last as *mut cmdq_item_list)).tqh_last;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmdq_insert_after(
    mut after: *mut cmdq_item,
    mut item: *mut cmdq_item,
) -> *mut cmdq_item {
    let mut c: *mut client = (*after).client;
    let mut queue: *mut cmdq_list = (*after).queue;
    let mut next: *mut cmdq_item = ::core::ptr::null_mut::<cmdq_item>();
    loop {
        next = (*item).next;
        (*item).next = (*after).next;
        (*after).next = item;
        if !c.is_null() {
            (*c).references += 1;
        }
        (*item).client = c;
        (*item).queue = queue as *mut cmdq_list;
        (*item).entry.tqe_next = (*after).entry.tqe_next;
        if !(*item).entry.tqe_next.is_null() {
            (*(*item).entry.tqe_next).entry.tqe_prev = &raw mut (*item).entry.tqe_next;
        } else {
            (*queue).list.tqh_last = &raw mut (*item).entry.tqe_next;
        }
        (*after).entry.tqe_next = item;
        (*item).entry.tqe_prev = &raw mut (*after).entry.tqe_next;
        log_debug(
            b"%s %s: %s after %s\0".as_ptr() as *const ::core::ffi::c_char,
            b"cmdq_insert_after\0".as_ptr() as *const ::core::ffi::c_char,
            cmdq_name(c),
            (*item).name,
            (*after).name,
        );
        after = item;
        item = next;
        if item.is_null() {
            break;
        }
    }
    return after;
}
/// Fires a command hook under a built event name.
///
/// A queue marked [`CMDQ_STATE_NOHOOKS`] returns before the name is built, the
/// way the C function returned before `xvasprintf`. The name is assembled in
/// full first; a refused allocation is fatal under that same diagnostic. The
/// owned C string is borrowed for the synchronous [`events_fire`] and dropped
/// afterwards, so there is no C `free` and no second copy.
pub(crate) unsafe fn cmdq_insert_hook(
    _s: *mut session,
    item: *mut cmdq_item,
    current: *mut cmd_find_state,
    build: impl FnOnce(&mut ByteWriter),
) {
    let mut cmd: *mut cmd = (*item).cmd;
    let mut args: *mut args = cmd_get_args(cmd);
    let mut ae: *mut args_entry = ::core::ptr::null_mut::<args_entry>();
    let mut av: *mut args_value = ::core::ptr::null_mut::<args_value>();
    let mut ep: *mut event_payload = ::core::ptr::null_mut::<event_payload>();
    let mut tmp: [::core::ffi::c_char; 32] = [0; 32];
    let mut flag: ::core::ffi::c_char = 0;
    let mut arguments: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut i: u_int = 0;
    let mut value: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    if (*(*item).state).flags & CMDQ_STATE_NOHOOKS != 0 {
        return;
    }
    let name = build_c_string_or_fatal(build);
    ep = event_payload_create();
    if !current.is_null() {
        event_payload_set_target(ep, current);
    }
    event_payload_set_pointer(
        ep,
        b"_cmdq_item\0".as_ptr() as *const ::core::ffi::c_char,
        item as *mut ::core::ffi::c_void,
        None,
    );
    arguments = args_print(args);
    event_payload_set_string(ep, c"arguments".as_ptr(), |value| value.c_str(arguments));
    free(arguments as *mut ::core::ffi::c_void);
    i = 0 as u_int;
    while i < args_count(args) {
        xsnprintf(
            &raw mut tmp as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 32]>(),
            b"argument_%u\0".as_ptr() as *const ::core::ffi::c_char,
            i,
        );
        event_payload_set_string(ep, &raw const tmp as *const ::core::ffi::c_char, |value| {
            value.c_str(args_string(args, i))
        });
        i = i.wrapping_add(1);
    }
    flag = args_first(args, &raw mut ae) as ::core::ffi::c_char;
    while flag as ::core::ffi::c_int != 0 as ::core::ffi::c_int {
        value = args_get(args, flag as u_char);
        xsnprintf(
            &raw mut tmp as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 32]>(),
            b"flag_%c\0".as_ptr() as *const ::core::ffi::c_char,
            flag as ::core::ffi::c_int,
        );
        // A flag without a value is reported as present, not as empty.
        event_payload_set_string(ep, &raw const tmp as *const ::core::ffi::c_char, |text| {
            if value.is_null() {
                text.bytes(b"1");
            } else {
                text.c_str(value);
            }
        });
        i = 0 as u_int;
        av = args_first_value(args, flag as u_char);
        while !av.is_null() {
            xsnprintf(
                &raw mut tmp as *mut ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 32]>(),
                b"flag_%c_%u\0".as_ptr() as *const ::core::ffi::c_char,
                flag as ::core::ffi::c_int,
                i,
            );
            event_payload_set_string(ep, &raw const tmp as *const ::core::ffi::c_char, |text| {
                text.c_str((*av).c2rust_unnamed.string)
            });
            i = i.wrapping_add(1);
            av = args_next_value(av);
        }
        flag = args_next(&raw mut ae) as ::core::ffi::c_char;
    }
    events_fire(name.as_ptr(), ep);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmdq_continue(mut item: *mut cmdq_item) {
    (*item).flags &= !CMDQ_WAITING;
}
/// Defers command completion effects until [`cmdq_complete_pending`] is called.
///
/// The queue continues to own `item`. A caller that receives `true` must return
/// `CMD_RETURN_WAIT` and complete every success, failure, and cancellation path
/// exactly once before discarding its borrowed item pointer.
///
/// # Safety
/// `item` must be the live command item currently executing in `cmdq_next`.
pub(crate) unsafe fn cmdq_defer_completion(item: *mut cmdq_item) -> bool {
    if (*item).r#type != cmdq_type::CMDQ_COMMAND
        || (*item).queue.is_null()
        || (*(*item).queue).item != item
        || (*item).flags & (CMDQ_FIRED | CMDQ_COMPLETION_PENDING) != 0
    {
        return false;
    }

    let completion_client = (*item).client;
    if !completion_client.is_null() {
        (*completion_client).references += 1;
    }
    (*item).completion_client = completion_client;
    (*item).flags |= CMDQ_COMPLETION_PENDING;
    true
}
unsafe fn cmdq_release_completion_client(item: *mut cmdq_item) {
    let completion_client = (*item).completion_client;
    if completion_client.is_null() {
        return;
    }
    (*item).completion_client = ::core::ptr::null_mut::<client>();
    server_client_unref(completion_client);
}
unsafe extern "C" fn cmdq_remove(mut item: *mut cmdq_item) {
    cmdq_release_completion_client(item);
    if !(*item).client.is_null() {
        server_client_unref((*item).client);
    }
    if !(*item).cmdlist.is_null() {
        cmd_list_free((*item).cmdlist);
    }
    cmdq_free_state((*item).state);
    if !(*item).entry.tqe_next.is_null() {
        (*(*item).entry.tqe_next).entry.tqe_prev = (*item).entry.tqe_prev;
    } else {
        (*(*item).queue).list.tqh_last = (*item).entry.tqe_prev;
    }
    *(*item).entry.tqe_prev = (*item).entry.tqe_next;
    free((*item).name as *mut ::core::ffi::c_void);
    free(item as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn cmdq_remove_group(mut item: *mut cmdq_item) {
    let mut this: *mut cmdq_item = ::core::ptr::null_mut::<cmdq_item>();
    let mut next: *mut cmdq_item = ::core::ptr::null_mut::<cmdq_item>();
    if (*item).group == 0 as u_int {
        return;
    }
    this = (*item).entry.tqe_next;
    while !this.is_null() {
        next = (*this).entry.tqe_next;
        if (*this).group == (*item).group {
            cmdq_remove(this);
        }
        this = next;
    }
}
unsafe extern "C" fn cmdq_empty_command(
    _item: *mut cmdq_item,
    _data: *mut ::core::ffi::c_void,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    return cmd_retval::CMD_RETURN_NORMAL;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmdq_get_command(
    mut cmdlist: *mut cmd_list,
    mut state: *mut cmdq_state,
) -> *mut cmdq_item {
    let mut item: *mut cmdq_item = ::core::ptr::null_mut::<cmdq_item>();
    let mut first: *mut cmdq_item = ::core::ptr::null_mut::<cmdq_item>();
    let mut last: *mut cmdq_item = ::core::ptr::null_mut::<cmdq_item>();
    let mut cmd: *mut cmd = ::core::ptr::null_mut::<cmd>();
    let mut entry: *const cmd_entry = ::core::ptr::null::<cmd_entry>();
    let mut created: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    cmd = cmd_list_first(cmdlist);
    if cmd.is_null() {
        return cmdq_get_callback1(
            b"cmdq_empty_command\0".as_ptr() as *const ::core::ffi::c_char,
            Some(
                cmdq_empty_command
                    as unsafe extern "C" fn(
                        *mut cmdq_item,
                        *mut ::core::ffi::c_void,
                        &mut crate::app::driver::IoContext<'_>,
                    ) -> cmd_retval,
            ),
            ::core::ptr::null_mut::<::core::ffi::c_void>(),
        );
    }
    if state.is_null() {
        state = cmdq_new_state(
            ::core::ptr::null_mut::<cmd_find_state>(),
            ::core::ptr::null_mut::<key_event>(),
            0 as ::core::ffi::c_int,
        ) as *mut cmdq_state;
        created = 1 as ::core::ffi::c_int;
    }
    while !cmd.is_null() {
        entry = cmd_get_entry(cmd);
        item = xcalloc(1 as size_t, ::core::mem::size_of::<cmdq_item>()) as *mut cmdq_item;
        xasprintf(
            &raw mut (*item).name,
            b"[%s/%p]\0".as_ptr() as *const ::core::ffi::c_char,
            (*entry).name,
            item,
        );
        (*item).r#type = cmdq_type::CMDQ_COMMAND;
        (*item).group = cmd_get_group(cmd);
        (*item).state = cmdq_link_state(state);
        (*item).cmdlist = cmdlist;
        (*item).cmd = cmd;
        (*cmdlist).references += 1;
        log_debug(
            b"%s: %s group %u\0".as_ptr() as *const ::core::ffi::c_char,
            b"cmdq_get_command\0".as_ptr() as *const ::core::ffi::c_char,
            (*item).name,
            (*item).group,
        );
        if first.is_null() {
            first = item;
        }
        if !last.is_null() {
            (*last).next = item;
        }
        last = item;
        cmd = cmd_list_next(cmd);
    }
    if created != 0 {
        cmdq_free_state(state);
    }
    return first;
}
unsafe extern "C" fn cmdq_find_flag(
    mut item: *mut cmdq_item,
    mut fs: *mut cmd_find_state,
    mut flag: *const cmd_entry_flag,
) -> cmd_retval {
    let mut value: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    if (*flag).flag as ::core::ffi::c_int == 0 as ::core::ffi::c_int {
        cmd_find_from_client(fs, (*item).target_client, 0 as ::core::ffi::c_int);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    value = args_get(cmd_get_args((*item).cmd), (*flag).flag as u_char);
    if cmd_find_target(fs, item, value, (*flag).r#type, (*flag).flags) != 0 as ::core::ffi::c_int {
        cmd_find_clear_state(fs, 0 as ::core::ffi::c_int);
        return cmd_retval::CMD_RETURN_ERROR;
    }
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe extern "C" fn cmdq_add_message(mut item: *mut cmdq_item) {
    let mut c: *mut client = (*item).client;
    let mut state: *mut cmdq_state = (*item).state;
    let mut key: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut tmp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut uid: uid_t = 0;
    let mut pw: *mut passwd = ::core::ptr::null_mut::<passwd>();
    let mut user: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    tmp = cmd_print((*item).cmd);
    if !c.is_null() {
        uid = proc_get_peer_uid((*c).peer);
        if uid != -1 as ::core::ffi::c_int as uid_t && uid != getuid() {
            pw = getpwuid(uid);
            if !pw.is_null() {
                xasprintf(
                    &raw mut user,
                    b"[%s]\0".as_ptr() as *const ::core::ffi::c_char,
                    (*pw).pw_name,
                );
            } else {
                user = xstrdup(b"[unknown]\0".as_ptr() as *const ::core::ffi::c_char);
            }
        } else {
            user = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
        }
        if !(*c).session.is_null()
            && (*state).event.key != key_code_special::KEYC_NONE.0 as key_code
        {
            key = key_string_lookup_key((*state).event.key, 0 as ::core::ffi::c_int);
            server_add_message(|message| {
                message.c_str((*c).name);
                message.c_str(user);
                message.bytes(b" key ");
                message.c_str(key);
                message.bytes(b": ");
                message.c_str(tmp);
            });
        } else {
            server_add_message(|message| {
                message.c_str((*c).name);
                message.c_str(user);
                message.bytes(b" command: ");
                message.c_str(tmp);
            });
        }
        free(user as *mut ::core::ffi::c_void);
    } else {
        server_add_message(|message| {
            message.bytes(b"command: ");
            message.c_str(tmp);
        });
    }
    free(tmp as *mut ::core::ffi::c_void);
}
unsafe fn cmdq_finish_command(
    item: *mut cmdq_item,
    retval: cmd_retval,
    completion_client: *mut client,
    use_stored_find_state: bool,
) {
    let state = (*item).state;
    let entry = cmd_get_entry((*item).cmd);
    let flags = ((*state).flags & CMDQ_STATE_CONTROL != 0) as ::core::ffi::c_int;
    let mut fsp = ::core::ptr::null_mut::<cmd_find_state>();
    let mut fs: cmd_find_state = cmd_find_state {
        flags: 0,
        current: ::core::ptr::null_mut::<cmd_find_state>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        w: ::core::ptr::null_mut::<window>(),
        wp: ::core::ptr::null_mut::<window_pane>(),
        idx: 0,
    };

    if retval.0 == cmd_retval::CMD_RETURN_ERROR.0 {
        if use_stored_find_state && cmd_find_valid_state(&raw mut (*item).target) != 0 {
            fsp = &raw mut (*item).target;
        } else if use_stored_find_state && cmd_find_valid_state(&raw mut (*state).current) != 0 {
            fsp = &raw mut (*state).current;
        } else if ((*item).client.is_null() || !(*(*item).client).session.is_null())
            && cmd_find_from_client(&raw mut fs, (*item).client, 0 as ::core::ffi::c_int)
                == 0 as ::core::ffi::c_int
        {
            fsp = &raw mut fs;
        }
        cmdq_insert_hook(
            if !fsp.is_null() {
                (*fsp).s
            } else {
                ::core::ptr::null_mut::<session>()
            },
            item,
            fsp,
            |name| name.bytes(b"command-error"),
        );
        cmdq_guard(
            item,
            b"error\0".as_ptr() as *const ::core::ffi::c_char,
            flags,
        );
        return;
    }

    if (*entry).flags & CMD_AFTERHOOK != 0 {
        let saved = (*item).client;
        (*item).client = completion_client;
        if use_stored_find_state && cmd_find_valid_state(&raw mut (*item).target) != 0 {
            fsp = &raw mut (*item).target;
        } else if use_stored_find_state && cmd_find_valid_state(&raw mut (*state).current) != 0 {
            fsp = &raw mut (*state).current;
        } else if (completion_client.is_null() || !(*completion_client).session.is_null())
            && cmd_find_from_client(&raw mut fs, completion_client, 0 as ::core::ffi::c_int)
                == 0 as ::core::ffi::c_int
        {
            fsp = &raw mut fs;
        }
        if !fsp.is_null() {
            cmdq_insert_hook((*fsp).s, item, fsp, |name| {
                name.bytes(b"after-");
                name.c_str((*entry).name);
            });
        }
        (*item).client = saved;
    }
    cmdq_guard(item, b"end\0".as_ptr() as *const ::core::ffi::c_char, flags);
}
unsafe fn cmdq_fire_command(
    mut item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut name: *const ::core::ffi::c_char = cmdq_name((*item).client);
    let mut state: *mut cmdq_state = (*item).state;
    let mut cmd: *mut cmd = (*item).cmd;
    let mut args: *mut args = cmd_get_args(cmd);
    let mut entry: *const cmd_entry = cmd_get_entry(cmd);
    let mut tc: *mut client = ::core::ptr::null_mut::<client>();
    let mut saved: *mut client = (*item).client;
    let mut retval: cmd_retval = cmd_retval::CMD_RETURN_NORMAL;
    let mut flags: ::core::ffi::c_int = 0;
    let mut quiet: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut tmp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if cfg_finished != 0 {
        cmdq_add_message(item);
    }
    if log_get_level() > 1 as ::core::ffi::c_int {
        tmp = cmd_print(cmd);
        log_debug(
            b"%s %s: (%u) %s\0".as_ptr() as *const ::core::ffi::c_char,
            b"cmdq_fire_command\0".as_ptr() as *const ::core::ffi::c_char,
            name,
            (*item).group,
            tmp,
        );
        free(tmp as *mut ::core::ffi::c_void);
    }
    flags = ((*state).flags & CMDQ_STATE_CONTROL != 0) as ::core::ffi::c_int;
    cmdq_guard(
        item,
        b"begin\0".as_ptr() as *const ::core::ffi::c_char,
        flags,
    );
    if (*item).client.is_null() {
        (*item).client = cmd_find_client(
            item,
            ::core::ptr::null::<::core::ffi::c_char>(),
            1 as ::core::ffi::c_int,
        );
    }
    if (*entry).flags & CMD_CLIENT_CANFAIL != 0 {
        quiet = 1 as ::core::ffi::c_int;
    }
    '_out: {
        if (*entry).flags & CMD_CLIENT_CFLAG != 0 {
            tc = cmd_find_client(item, args_get(args, 'c' as u_char), quiet);
            if tc.is_null() && quiet == 0 {
                retval = cmd_retval::CMD_RETURN_ERROR;
                break '_out;
            }
        } else if (*entry).flags & CMD_CLIENT_TFLAG != 0 {
            tc = cmd_find_client(item, args_get(args, 't' as u_char), quiet);
            if tc.is_null() && quiet == 0 {
                retval = cmd_retval::CMD_RETURN_ERROR;
                break '_out;
            }
        } else {
            tc = cmd_find_client(
                item,
                ::core::ptr::null::<::core::ffi::c_char>(),
                1 as ::core::ffi::c_int,
            );
        }
        (*item).target_client = tc;
        retval = cmdq_find_flag(item, &raw mut (*item).source, &raw const (*entry).source);
        if retval.0 != cmd_retval::CMD_RETURN_ERROR.0 {
            retval = cmdq_find_flag(item, &raw mut (*item).target, &raw const (*entry).target);
            if retval.0 != cmd_retval::CMD_RETURN_ERROR.0 {
                retval = (*entry).exec.expect("non-null function pointer")(cmd, item, io);
            }
        }
    }
    let completion_client = (*item).client;
    (*item).client = saved;
    if retval.0 == cmd_retval::CMD_RETURN_WAIT.0 && (*item).flags & CMDQ_COMPLETION_PENDING != 0 {
        return retval;
    }

    cmdq_finish_command(item, retval, completion_client, true);
    if (*item).flags & CMDQ_COMPLETION_PENDING != 0 {
        (*item).flags &= !CMDQ_COMPLETION_PENDING;
        cmdq_release_completion_client(item);
    }
    return retval;
}
/// Applies deferred command effects and makes the queue item runnable again.
///
/// This may be called from an I/O dispatch turn outside `cmdq_next`. It does
/// the normal queue drain itself, so `item` is no longer valid after a `true`
/// return. This also releases an item owned by a client that was lost while the
/// lifecycle operation was pending.
///
/// # Safety
/// `item` must still be the queue-owned waiting item previously accepted by
/// `cmdq_defer_completion`, and `io` must belong to the current role driver.
pub(crate) unsafe fn cmdq_complete_pending(
    item: *mut cmdq_item,
    retval: cmd_retval,
    io: &mut crate::app::driver::IoContext<'_>,
) -> bool {
    if (*item).r#type != cmdq_type::CMDQ_COMMAND
        || retval.0 == cmd_retval::CMD_RETURN_WAIT.0
        || (*item).flags & (CMDQ_FIRED | CMDQ_WAITING | CMDQ_COMPLETION_PENDING)
            != (CMDQ_FIRED | CMDQ_WAITING | CMDQ_COMPLETION_PENDING)
    {
        return false;
    }

    let queue_client = (*item).client;
    if !queue_client.is_null() {
        (*queue_client).references += 1;
    }
    let completion_client = (*item).completion_client;
    (*item).flags &= !CMDQ_COMPLETION_PENDING;
    // The source, target and inherited current state are borrowed model pointers.
    // A deferred lifecycle operation may have freed them, so resolve only from
    // the retained client instead of probing the stored pointers.
    cmdq_finish_command(item, retval, completion_client, false);
    if retval.0 == cmd_retval::CMD_RETURN_ERROR.0 {
        cmdq_remove_group(item);
    }
    cmdq_release_completion_client(item);
    cmdq_continue(item);
    cmdq_next(queue_client, io);
    io.request_core_turn();
    if !queue_client.is_null() {
        server_client_unref(queue_client);
    }
    true
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmdq_get_callback1(
    mut name: *const ::core::ffi::c_char,
    mut cb: cmdq_cb,
    mut data: *mut ::core::ffi::c_void,
) -> *mut cmdq_item {
    let mut item: *mut cmdq_item = ::core::ptr::null_mut::<cmdq_item>();
    item = xcalloc(1 as size_t, ::core::mem::size_of::<cmdq_item>()) as *mut cmdq_item;
    xasprintf(
        &raw mut (*item).name,
        b"[%s/%p]\0".as_ptr() as *const ::core::ffi::c_char,
        name,
        item,
    );
    (*item).r#type = cmdq_type::CMDQ_CALLBACK;
    (*item).group = 0 as u_int;
    (*item).state = cmdq_new_state(
        ::core::ptr::null_mut::<cmd_find_state>(),
        ::core::ptr::null_mut::<key_event>(),
        0 as ::core::ffi::c_int,
    );
    (*item).cb = cb;
    (*item).data = data;
    return item;
}
unsafe extern "C" fn cmdq_error_callback(
    mut item: *mut cmdq_item,
    mut data: *mut ::core::ffi::c_void,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut error: *mut ::core::ffi::c_char = data as *mut ::core::ffi::c_char;
    cmdq_error_fmt(item, |message| message.c_str(error));
    free(error as *mut ::core::ffi::c_void);
    return cmd_retval::CMD_RETURN_NORMAL;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmdq_get_error(mut error: *const ::core::ffi::c_char) -> *mut cmdq_item {
    return cmdq_get_callback1(
        b"cmdq_error_callback\0".as_ptr() as *const ::core::ffi::c_char,
        Some(
            cmdq_error_callback
                as unsafe extern "C" fn(
                    *mut cmdq_item,
                    *mut ::core::ffi::c_void,
                    &mut crate::app::driver::IoContext<'_>,
                ) -> cmd_retval,
        ),
        xstrdup(error) as *mut ::core::ffi::c_void,
    );
}
unsafe fn cmdq_fire_callback(
    mut item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    return (*item).cb.expect("non-null function pointer")(item, (*item).data, io);
}
#[unsafe(no_mangle)]
pub unsafe fn cmdq_next(mut c: *mut client, io: &mut crate::app::driver::IoContext<'_>) -> u_int {
    let mut queue: *mut cmdq_list = cmdq_get(c);
    let mut name: *const ::core::ffi::c_char = cmdq_name(c);
    let mut item: *mut cmdq_item = ::core::ptr::null_mut::<cmdq_item>();
    let mut retval: cmd_retval = cmd_retval::CMD_RETURN_NORMAL;
    let mut items: u_int = 0 as u_int;
    static mut number: u_int = 0;
    if (*queue).list.tqh_first.is_null() {
        log_debug(
            b"%s %s: empty\0".as_ptr() as *const ::core::ffi::c_char,
            b"cmdq_next\0".as_ptr() as *const ::core::ffi::c_char,
            name,
        );
        return 0 as u_int;
    }
    if (*(*queue).list.tqh_first).flags & CMDQ_WAITING != 0 {
        log_debug(
            b"%s %s: waiting\0".as_ptr() as *const ::core::ffi::c_char,
            b"cmdq_next\0".as_ptr() as *const ::core::ffi::c_char,
            name,
        );
        return 0 as u_int;
    }
    log_debug(
        b"%s %s: enter\0".as_ptr() as *const ::core::ffi::c_char,
        b"cmdq_next\0".as_ptr() as *const ::core::ffi::c_char,
        name,
    );
    '_waiting: {
        loop {
            (*queue).item = (*queue).list.tqh_first;
            item = (*queue).item;
            if item.is_null() {
                break;
            }
            log_debug(
                b"%s %s: %s (%d), flags %x\0".as_ptr() as *const ::core::ffi::c_char,
                b"cmdq_next\0".as_ptr() as *const ::core::ffi::c_char,
                name,
                (*item).name,
                (*item).r#type.0,
                (*item).flags,
            );
            if (*item).flags & CMDQ_WAITING != 0 {
                break '_waiting;
            }
            if !(*item).flags & CMDQ_FIRED != 0 {
                (*item).time = time(::core::ptr::null_mut::<time_t>());
                number = number.wrapping_add(1);
                (*item).number = number;
                match (*item).r#type {
                    cmdq_type::CMDQ_COMMAND => {
                        retval = cmdq_fire_command(item, io);
                        if retval.0 == cmd_retval::CMD_RETURN_ERROR.0
                            && (*item).flags & CMDQ_COMPLETION_PENDING == 0
                        {
                            cmdq_remove_group(item);
                        }
                    }
                    cmdq_type::CMDQ_CALLBACK => {
                        retval = cmdq_fire_callback(item, io);
                    }
                    _ => {
                        retval = cmd_retval::CMD_RETURN_ERROR;
                    }
                }
                (*item).flags |= CMDQ_FIRED;
                if retval.0 == cmd_retval::CMD_RETURN_WAIT.0 {
                    (*item).flags |= CMDQ_WAITING;
                    break '_waiting;
                } else {
                    items = items.wrapping_add(1);
                }
            }
            cmdq_remove(item);
        }
        (*queue).item = ::core::ptr::null_mut::<cmdq_item>();
        log_debug(
            b"%s %s: exit (empty)\0".as_ptr() as *const ::core::ffi::c_char,
            b"cmdq_next\0".as_ptr() as *const ::core::ffi::c_char,
            name,
        );
        return items;
    }
    log_debug(
        b"%s %s: exit (wait)\0".as_ptr() as *const ::core::ffi::c_char,
        b"cmdq_next\0".as_ptr() as *const ::core::ffi::c_char,
        name,
    );
    return items;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmdq_running(mut c: *mut client) -> *mut cmdq_item {
    let mut queue: *mut cmdq_list = cmdq_get(c);
    if (*queue).item.is_null() {
        return ::core::ptr::null_mut::<cmdq_item>();
    }
    if (*(*queue).item).flags & CMDQ_WAITING != 0 {
        return ::core::ptr::null_mut::<cmdq_item>();
    }
    return (*queue).item;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmdq_guard(
    mut item: *mut cmdq_item,
    mut guard: *const ::core::ffi::c_char,
    mut flags: ::core::ffi::c_int,
) {
    let mut c: *mut client = (*item).client;
    let mut t: ::core::ffi::c_long = (*item).time;
    let mut number: u_int = (*item).number;
    if !c.is_null() && (*c).flags & CLIENT_CONTROL as uint64_t != 0 {
        control_write_guard(c, guard, t, number, flags);
    }
}
/// Sends raw bytes to the item's client, without any C string boundary.
pub(crate) unsafe fn cmdq_print_data(item: *mut cmdq_item, bytes: &[u8]) {
    server_client_print((*item).client, 1 as ::core::ffi::c_int, bytes);
}

/// Prints the contents of a NUL-terminated string.
///
/// # Safety
/// `value` must point at a NUL-terminated string valid for this call.
pub(crate) unsafe fn cmdq_print_c_str(item: *mut cmdq_item, value: *const ::core::ffi::c_char) {
    cmdq_print_data(item, CStr::from_ptr(value).to_bytes());
}

/// Builds one message and prints it.
///
/// The message is assembled in full before anything is sent, and ends at its
/// first NUL byte because the `xvasprintf` this replaced produced a C string.
/// A failed allocation is fatal for the same reason it was there: there is no
/// partial message to fall back to, and the abandoned message never reaches
/// `item`.
///
/// The failure goes to [`fatal`], the same sink `xvasprintf` used, rather than
/// to a second diagnostic writer of its own. `fatal` prefixes `strerror(errno)`,
/// which stays accurate here: the only failure this can report in practice is a
/// refused allocation, which reached `malloc` and left `ENOMEM` behind. Naming
/// `xvasprintf` keeps the line comparable with the fixed C tmux, which reported
/// the same failure from there. Like the C path, the line itself is best effort:
/// writing it allocates, so a truly exhausted process still only gets the exit
/// status.
pub(crate) unsafe fn cmdq_print_fmt(item: *mut cmdq_item, build: impl FnOnce(&mut ByteWriter)) {
    match try_build_bytes(build) {
        Ok(message) => cmdq_print_data(item, c_string_bytes(&message)),
        Err(_cause) => fatal(b"xvasprintf\0".as_ptr() as *const ::core::ffi::c_char),
    }
}
/// Builds one error message and reports it to whichever sink the item's client
/// selects.
///
/// Assembly and the fatal-on-failure policy match [`cmdq_print_fmt`]. The
/// message is NUL-terminated here because the sinks it reaches are still C
/// variadic formatters, each retired by its own task; the buffer stays owned by
/// this function, so no allocation is handed across that boundary.
pub(crate) unsafe fn cmdq_error_fmt(item: *mut cmdq_item, build: impl FnOnce(&mut ByteWriter)) {
    match try_build_c_string(build) {
        Ok(mut message) => cmdq_error_report(item, &mut message),
        Err(_cause) => fatal(b"xvasprintf\0".as_ptr() as *const ::core::ffi::c_char),
    }
}

/// Picks the sink for one built error message.
///
/// An item with no client is reporting about the command source rather than to
/// a person; a client that cannot show a status line is written to directly;
/// everything else lands on the status line.
unsafe fn cmdq_error_report(item: *mut cmdq_item, message: &mut [u8]) {
    let text = message.as_ptr() as *const ::core::ffi::c_char;
    log_debug(
        b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"cmdq_error\0".as_ptr() as *const ::core::ffi::c_char,
        text,
    );

    let c: *mut client = (*item).client;
    if c.is_null() {
        cmdq_error_record_for_source((*item).cmd, text);
        return;
    }
    if (*c).session.is_null() || (*c).flags & CLIENT_CONTROL as uint64_t != 0 {
        cmdq_error_write_to_client(c, text);
        return;
    }

    // The status line shows the message as a sentence, so it starts with a
    // capital. An empty message capitalises its own terminator, which leaves it
    // empty, exactly as the C path did.
    message[0] = toupper(message[0] as ::core::ffi::c_int) as u8;
    status_message_set(
        c,
        -1 as ::core::ffi::c_int,
        1 as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
        |line| line.bytes(c_string_bytes(message)),
    );
}

/// Reports an error that has no client to show it to: it becomes a config load
/// cause while the config is still running, and a server message afterwards.
/// Either way it is prefixed with the command's source position when there is
/// one.
unsafe fn cmdq_error_record_for_source(cmd: *mut cmd, text: *const ::core::ffi::c_char) {
    let mut file: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut line: u_int = 0;
    cmd_get_source(cmd, &raw mut file, &raw mut line);

    if cfg_finished == 0 {
        if !file.is_null() {
            cfg_add_cause(|cause| {
                cause.c_str(file);
                write!(cause, ":{line}: ");
                cause.c_str(text);
            });
        } else {
            cfg_add_cause(|cause| cause.c_str(text));
        }
    } else if !file.is_null() {
        server_add_message(|message| {
            message.bytes(b"message: ");
            message.c_str(file);
            write!(message, ":{line}: ");
            message.c_str(text);
        });
    } else {
        server_add_message(|message| {
            message.bytes(b"message: ");
            message.c_str(text);
        });
    }
}

/// Writes an error straight to a client that has no status line to put it on,
/// and makes that client exit non-zero. The server message log keeps the
/// message as built, before any sanitizing.
unsafe fn cmdq_error_write_to_client(c: *mut client, text: *const ::core::ffi::c_char) {
    server_add_message(|message| {
        message.c_str((*c).name);
        message.bytes(b" message: ");
        message.c_str(text);
    });

    // A client that never announced UTF-8 support gets a sanitized copy, which
    // `utf8_sanitize` allocates for us to free.
    let sanitized = (!(*c).flags & CLIENT_UTF8 as uint64_t != 0).then(|| utf8_sanitize(text));
    let text: *const ::core::ffi::c_char = match sanitized {
        Some(sanitized) => sanitized,
        None => text,
    };

    if (*c).flags & CLIENT_CONTROL as uint64_t != 0 {
        control_write_fmt(c, |line| line.c_str(text));
    } else {
        file_error_fmt(c, |message| {
            message.c_str(text);
            message.bytes(b"\n");
        });
    }
    (*c).retval = 1 as ::core::ffi::c_int;

    if let Some(sanitized) = sanitized {
        free(sanitized as *mut ::core::ffi::c_void);
    }
}

#[cfg(test)]
mod tests {
    mod completion_behavior_tests {
        use std::mem::MaybeUninit;
        use std::path::Path;
        use std::process::Command;
        use std::sync::atomic::{AtomicUsize, Ordering};

        use super::super::*;
        use crate::app::driver::{RoleDriver, run_role};
        use crate::command::arguments::args_parse;
        use crate::command::cmd::cmd_find_type;

        static FOLLOWUP_COUNT: AtomicUsize = AtomicUsize::new(0);
        static PRUNED_COUNT: AtomicUsize = AtomicUsize::new(0);
        static SURVIVOR_COUNT: AtomicUsize = AtomicUsize::new(0);
        static WAIT_COUNT: AtomicUsize = AtomicUsize::new(0);

        const DEFERRED_COMPLETION_CHILD_ENV: &str = "SOMA_WP7_CMDQ_COMPLETION_CHILD";
        const DEFERRED_COMPLETION_CHILD_TEST: &str = "command::cmd_queue::tests::completion_behavior_tests::deferred_completion_queue_transitions_child";

        fn run_isolated_child(environment: &str, test: &str) {
            let root = Path::new(env!("CARGO_MANIFEST_DIR"));
            let executable = std::env::current_exe().expect("missing unit-test executable");
            let status = Command::new("/usr/bin/timeout")
                .args([
                    "--signal=TERM",
                    "--kill-after=2s",
                    "10s",
                    "/usr/bin/bwrap",
                    "--unshare-all",
                    "--die-with-parent",
                    "--new-session",
                    "--ro-bind",
                    "/",
                    "/",
                    "--tmpfs",
                    "/tmp",
                    "--proc",
                    "/proc",
                    "--dev",
                    "/dev",
                    "--clearenv",
                    "--setenv",
                    "PATH",
                    "/bin:/usr/bin",
                    "--setenv",
                    environment,
                    "1",
                    "--chdir",
                ])
                .arg(root)
                .arg(executable)
                .args(["--exact", test, "--nocapture", "--test-threads=1"])
                .status()
                .expect("failed to launch isolated cmdq child");
            assert!(status.success(), "isolated cmdq child failed: {status}");
        }

        const NO_TARGET: cmd_entry_flag = cmd_entry_flag {
            flag: 0,
            r#type: cmd_find_type::CMD_FIND_PANE,
            flags: 0,
        };

        static mut DEFER_ENTRY: cmd_entry = cmd_entry {
            name: b"test-deferred\0".as_ptr().cast(),
            alias: core::ptr::null(),
            args: args_parse {
                template: b"\0".as_ptr().cast(),
                lower: 0,
                upper: 0,
                cb: None,
            },
            usage: b"\0".as_ptr().cast(),
            source: NO_TARGET,
            target: NO_TARGET,
            flags: 0,
            exec: Some(defer_command),
        };

        unsafe extern "C" fn defer_command(
            _cmd: *mut cmd,
            item: *mut cmdq_item,
            _io: &mut crate::app::driver::IoContext<'_>,
        ) -> cmd_retval {
            assert!(cmdq_defer_completion(item));
            cmd_retval::CMD_RETURN_WAIT
        }

        unsafe extern "C" fn count_followup(
            _item: *mut cmdq_item,
            _data: *mut core::ffi::c_void,
            _io: &mut crate::app::driver::IoContext<'_>,
        ) -> cmd_retval {
            FOLLOWUP_COUNT.fetch_add(1, Ordering::SeqCst);
            cmd_retval::CMD_RETURN_NORMAL
        }

        unsafe extern "C" fn count_pruned(
            _item: *mut cmdq_item,
            _data: *mut core::ffi::c_void,
            _io: &mut crate::app::driver::IoContext<'_>,
        ) -> cmd_retval {
            PRUNED_COUNT.fetch_add(1, Ordering::SeqCst);
            cmd_retval::CMD_RETURN_NORMAL
        }

        unsafe extern "C" fn count_survivor(
            _item: *mut cmdq_item,
            _data: *mut core::ffi::c_void,
            _io: &mut crate::app::driver::IoContext<'_>,
        ) -> cmd_retval {
            SURVIVOR_COUNT.fetch_add(1, Ordering::SeqCst);
            cmd_retval::CMD_RETURN_NORMAL
        }

        unsafe extern "C" fn wait_once(
            _item: *mut cmdq_item,
            _data: *mut core::ffi::c_void,
            _io: &mut crate::app::driver::IoContext<'_>,
        ) -> cmd_retval {
            WAIT_COUNT.fetch_add(1, Ordering::SeqCst);
            cmd_retval::CMD_RETURN_WAIT
        }

        unsafe fn test_client() -> *mut client {
            let mut allocation = Box::<MaybeUninit<client>>::new(MaybeUninit::zeroed());
            let client = Box::into_raw(allocation).cast::<client>();
            (*client).references = 100;
            (*client).queue = cmdq_new();
            (*client).environ = crate::environment::environ_create();
            client
        }

        unsafe fn free_test_client(client: *mut client) {
            assert_eq!((*client).references, 100);
            assert!((*(*client).queue).list.tqh_first.is_null());
            cmdq_free((*client).queue);
            crate::environment::environ_free((*client).environ);
            drop(Box::from_raw(client.cast::<MaybeUninit<client>>()));
        }

        unsafe fn deferred_item(group: u_int) -> (*mut cmdq_item, *mut cmd) {
            let command = Box::into_raw(Box::new(cmd {
                entry: &raw const DEFER_ENTRY,
                args: core::ptr::null_mut(),
                group,
                file: core::ptr::null_mut(),
                line: 0,
                parse_flags: 0,
                qentry: crate::command::cmd::C2Rust_Unnamed_33 {
                    tqe_next: core::ptr::null_mut(),
                    tqe_prev: core::ptr::null_mut(),
                },
            }));
            let item = xcalloc(1, core::mem::size_of::<cmdq_item>()).cast::<cmdq_item>();
            (*item).name = xstrdup(b"[test-deferred]\0".as_ptr().cast());
            (*item).r#type = cmdq_type::CMDQ_COMMAND;
            (*item).group = group;
            (*item).state = cmdq_new_state(
                core::ptr::null_mut(),
                core::ptr::null_mut(),
                CMDQ_STATE_NOHOOKS,
            );
            (*item).cmd = command;
            (item, command)
        }

        unsafe fn callback(name: &'static [u8], cb: cmdq_cb, group: u_int) -> *mut cmdq_item {
            let item = cmdq_get_callback1(name.as_ptr().cast(), cb, core::ptr::null_mut());
            (*item).group = group;
            item
        }

        fn reset_counts() {
            for count in [&FOLLOWUP_COUNT, &PRUNED_COUNT, &SURVIVOR_COUNT, &WAIT_COUNT] {
                count.store(0, Ordering::SeqCst);
            }
        }

        #[test]
        fn deferred_completion_exercises_real_queue_state_transitions() {
            run_isolated_child(
                DEFERRED_COMPLETION_CHILD_ENV,
                DEFERRED_COMPLETION_CHILD_TEST,
            );
        }

        #[test]
        fn deferred_completion_queue_transitions_child() {
            if std::env::var_os(DEFERRED_COMPLETION_CHILD_ENV).is_none() {
                return;
            }

            reset_counts();
            run_role(|| async {
                let mut driver = RoleDriver::start().expect("failed to start cmdq test driver");
                unsafe {
                    let client = test_client();

                    let (item, command) = deferred_item(1);
                    cmdq_append(client, item);
                    cmdq_append(client, callback(b"followup\0", Some(count_followup), 0));
                    assert_eq!((*client).references, 102);
                    assert!(
                        !cmdq_defer_completion(item),
                        "defer is only valid during dispatch"
                    );
                    assert_eq!((*client).references, 102);

                    assert_eq!(cmdq_next(client, &mut driver.io_context()), 0);
                    assert_eq!(FOLLOWUP_COUNT.load(Ordering::SeqCst), 0);
                    assert_eq!(
                        (*item).flags & (CMDQ_FIRED | CMDQ_WAITING | CMDQ_COMPLETION_PENDING),
                        CMDQ_FIRED | CMDQ_WAITING | CMDQ_COMPLETION_PENDING
                    );
                    assert_eq!((*client).references, 103);
                    assert!(!cmdq_complete_pending(
                        item,
                        cmd_retval::CMD_RETURN_WAIT,
                        &mut driver.io_context()
                    ));
                    assert_eq!(FOLLOWUP_COUNT.load(Ordering::SeqCst), 0);
                    assert!(cmdq_complete_pending(
                        item,
                        cmd_retval::CMD_RETURN_NORMAL,
                        &mut driver.io_context()
                    ));
                    assert_eq!(FOLLOWUP_COUNT.load(Ordering::SeqCst), 1);
                    assert!((*(*client).queue).list.tqh_first.is_null());
                    assert_eq!((*client).references, 100);
                    drop(Box::from_raw(command));

                    let (error_item, error_command) = deferred_item(7);
                    cmdq_append(client, error_item);
                    cmdq_append(client, callback(b"pruned\0", Some(count_pruned), 7));
                    cmdq_append(client, callback(b"survivor\0", Some(count_survivor), 8));
                    assert_eq!(cmdq_next(client, &mut driver.io_context()), 0);
                    let dangling = 1usize as *mut session;
                    (*error_item).target.s = dangling;
                    (*error_item).target.wl = 1usize as *mut winlink;
                    (*error_item).target.w = 1usize as *mut window;
                    (*error_item).target.wp = 1usize as *mut window_pane;
                    assert!(cmdq_complete_pending(
                        error_item,
                        cmd_retval::CMD_RETURN_ERROR,
                        &mut driver.io_context()
                    ));
                    assert_eq!(PRUNED_COUNT.load(Ordering::SeqCst), 0);
                    assert_eq!(SURVIVOR_COUNT.load(Ordering::SeqCst), 1);
                    assert!((*(*client).queue).list.tqh_first.is_null());
                    assert_eq!((*client).references, 100);
                    drop(Box::from_raw(error_command));

                    let waiting = callback(b"ordinary-wait\0", Some(wait_once), 0);
                    cmdq_append(client, waiting);
                    cmdq_append(
                        client,
                        callback(b"wait-followup\0", Some(count_followup), 0),
                    );
                    assert_eq!(cmdq_next(client, &mut driver.io_context()), 0);
                    assert_eq!(WAIT_COUNT.load(Ordering::SeqCst), 1);
                    assert_eq!(FOLLOWUP_COUNT.load(Ordering::SeqCst), 1);
                    assert_eq!(
                        (*waiting).flags & (CMDQ_FIRED | CMDQ_WAITING),
                        CMDQ_FIRED | CMDQ_WAITING
                    );
                    assert_eq!((*waiting).flags & CMDQ_COMPLETION_PENDING, 0);
                    cmdq_continue(waiting);
                    assert_eq!(cmdq_next(client, &mut driver.io_context()), 1);
                    assert_eq!(WAIT_COUNT.load(Ordering::SeqCst), 1);
                    assert_eq!(FOLLOWUP_COUNT.load(Ordering::SeqCst), 2);

                    free_test_client(client);
                }
                driver
                    .shutdown()
                    .await
                    .expect("cmdq test driver shutdown failed");
            })
            .expect("failed to create cmdq test runtime");
        }
    }

    mod add_format_tests {
        use std::sync::Once;

        use super::super::*;
        use crate::format::format_each;

        /// One `(key, value)` pair as `format_each` reported it.
        type Reported = (Vec<u8>, Option<Vec<u8>>);

        /// Makes the builtin table safe to walk on a bare tree. `socket_path` is
        /// the only global a tree with no client, session or window still reaches.
        fn arm_builtin_table() {
            static ARMED: Once = Once::new();
            ARMED.call_once(|| unsafe {
                crate::app::tmux::socket_path = c"/nonexistent/soma-cmdq-add-format-tests".as_ptr();
            });
        }

        fn stored_value(ft: *mut format_tree, key: &[u8]) -> Option<Vec<u8>> {
            let mut collected: Vec<Reported> = Vec::new();
            unsafe {
                format_each(ft, |key, value| {
                    collected.push((
                        key.to_bytes().to_vec(),
                        value.map(|value| value.to_bytes().to_vec()),
                    ));
                });
            }
            collected
                .into_iter()
                .find_map(|(k, v)| if k.as_slice() == key { v } else { None })
        }

        #[test]
        fn cmdq_add_format_builds_the_value_before_creating_the_tree() {
            arm_builtin_table();
            unsafe {
                let state = cmdq_new_state(
                    core::ptr::null_mut(),
                    core::ptr::null_mut(),
                    0 as ::core::ffi::c_int,
                );
                assert!((*state).formats.is_null());
                cmdq_add_format(state, c"cmdq_add_format_test_key".as_ptr(), |value| {
                    assert!(
                        (*state).formats.is_null(),
                        "the tree must not exist until the value is built",
                    );
                    value.bytes(b"payload");
                });
                let ft = (*state).formats;
                assert!(!ft.is_null());
                assert_eq!(
                    stored_value(ft, b"cmdq_add_format_test_key"),
                    Some(b"payload".to_vec()),
                );
                cmdq_free_state(state);
            }
        }

        #[test]
        fn cmdq_add_format_keeps_raw_bytes_and_stops_at_the_first_nul() {
            arm_builtin_table();
            unsafe {
                let state = cmdq_new_state(
                    core::ptr::null_mut(),
                    core::ptr::null_mut(),
                    0 as ::core::ffi::c_int,
                );
                cmdq_add_format(state, c"cmdq_add_format_raw".as_ptr(), |value| {
                    value.bytes(b"raw \xff\xfe")
                });
                cmdq_add_format(state, c"cmdq_add_format_nul".as_ptr(), |value| {
                    value.bytes(b"visible\0hidden")
                });
                let ft = (*state).formats;
                assert_eq!(
                    stored_value(ft, b"cmdq_add_format_raw"),
                    Some(b"raw \xff\xfe".to_vec()),
                );
                assert_eq!(
                    stored_value(ft, b"cmdq_add_format_nul"),
                    Some(b"visible".to_vec()),
                );
                cmdq_free_state(state);
            }
        }

        #[test]
        fn cmdq_add_format_reuses_the_tree_for_later_keys() {
            arm_builtin_table();
            unsafe {
                let state = cmdq_new_state(
                    core::ptr::null_mut(),
                    core::ptr::null_mut(),
                    0 as ::core::ffi::c_int,
                );
                cmdq_add_format(state, c"cmdq_add_format_first".as_ptr(), |value| {
                    value.bytes(b"one")
                });
                let first = (*state).formats;
                cmdq_add_format(state, c"cmdq_add_format_second".as_ptr(), |value| {
                    value.bytes(b"two")
                });
                assert_eq!((*state).formats, first);
                assert_eq!(
                    stored_value(first, b"cmdq_add_format_first"),
                    Some(b"one".to_vec()),
                );
                assert_eq!(
                    stored_value(first, b"cmdq_add_format_second"),
                    Some(b"two".to_vec()),
                );
                cmdq_free_state(state);
            }
        }
    }

    mod insert_hook_tests {
        use std::cell::Cell;
        use std::ffi::{CStr, c_char, c_void};

        use super::super::*;
        use crate::app::log::{log_add_level, log_open};
        use crate::command::arguments::{args_create, args_free};
        use crate::events::{events_add_sink, events_remove_sink};
        use crate::platform::alloc_failure_harness::{
            arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root,
            run_child,
        };

        /// Bytes the child's hook name carries. Odd and unused by other allocation
        /// cases so the interposer cannot match an unrelated reservation.
        const MESSAGE_SIZE: usize = 6193;

        const CHILD_ENV: &str = "SOMA_CMDQ_INSERT_HOOK_ALLOC_FAILURE_CHILD";
        const CHILD_TEST: &str =
            "command::cmd_queue::tests::insert_hook_tests::allocation_failure_child";
        const LOG_PREFIX: &str = "tmux-cmdq-insert-hook-allocation-";
        const PROCEEDED: &str = "proceeded";

        unsafe fn hook_item(flags: ::core::ffi::c_int) -> (*mut cmdq_item, *mut cmd, *mut args) {
            let args = args_create();
            let command = Box::into_raw(Box::new(cmd {
                entry: core::ptr::null(),
                args,
                group: 0,
                file: core::ptr::null_mut(),
                line: 0,
                parse_flags: 0,
                qentry: crate::command::cmd::C2Rust_Unnamed_33 {
                    tqe_next: core::ptr::null_mut(),
                    tqe_prev: core::ptr::null_mut(),
                },
            }));
            let item = xcalloc(1, core::mem::size_of::<cmdq_item>()).cast::<cmdq_item>();
            (*item).state = cmdq_new_state(core::ptr::null_mut(), core::ptr::null_mut(), flags);
            (*item).cmd = command;
            (item, command, args)
        }

        unsafe fn free_hook_item(item: *mut cmdq_item, command: *mut cmd, args: *mut args) {
            cmdq_free_state((*item).state);
            args_free(args);
            drop(Box::from_raw(command));
            free(item as *mut ::core::ffi::c_void);
        }

        unsafe fn capture_name(name: *const c_char, _ep: *mut event_payload, data: *mut c_void) {
            let captured = unsafe { &mut *(data as *mut Vec<Vec<u8>>) };
            captured.push(unsafe { CStr::from_ptr(name) }.to_bytes().to_vec());
        }

        #[test]
        fn cmdq_insert_hook_skips_the_name_when_hooks_are_disabled() {
            let built = Cell::new(false);
            unsafe {
                let (item, command, args) = hook_item(CMDQ_STATE_NOHOOKS);
                cmdq_insert_hook(core::ptr::null_mut(), item, core::ptr::null_mut(), |name| {
                    built.set(true);
                    name.bytes(b"command-error");
                });
                free_hook_item(item, command, args);
            }
            assert!(
                !built.get(),
                "CMDQ_STATE_NOHOOKS must return before the name is built",
            );
        }

        #[test]
        fn cmdq_insert_hook_fires_raw_and_dynamic_names() {
            let _registry = crate::events::tests::registry_turn();
            let mut captured: Vec<Vec<u8>> = Vec::new();
            unsafe {
                let (item, command, args) = hook_item(0);
                let raw = events_add_sink(
                    b"cmdq-hook-\xff\0".as_ptr().cast(),
                    Some(capture_name),
                    (&raw mut captured) as *mut c_void,
                );
                let dynamic = events_add_sink(
                    c"after-new-session".as_ptr(),
                    Some(capture_name),
                    (&raw mut captured) as *mut c_void,
                );
                let truncated = events_add_sink(
                    c"visible".as_ptr(),
                    Some(capture_name),
                    (&raw mut captured) as *mut c_void,
                );

                cmdq_insert_hook(core::ptr::null_mut(), item, core::ptr::null_mut(), |name| {
                    name.bytes(b"cmdq-hook-\xff")
                });
                let entry_name = b"new-session\0";
                cmdq_insert_hook(core::ptr::null_mut(), item, core::ptr::null_mut(), |name| {
                    name.bytes(b"after-");
                    name.c_str(entry_name.as_ptr().cast());
                });
                cmdq_insert_hook(core::ptr::null_mut(), item, core::ptr::null_mut(), |name| {
                    name.bytes(b"visible\0hidden")
                });

                events_remove_sink(raw);
                events_remove_sink(dynamic);
                events_remove_sink(truncated);
                free_hook_item(item, command, args);
            }
            assert_eq!(
                captured,
                vec![
                    b"cmdq-hook-\xff".to_vec(),
                    b"after-new-session".to_vec(),
                    b"visible".to_vec(),
                ],
            );
        }

        #[test]
        fn name_allocation_failure_exits_like_fatal() {
            prove_fatal(
                "cmdq-insert-hook-name",
                MESSAGE_SIZE,
                "fatal: Cannot allocate memory: xvasprintf",
            );
        }

        #[test]
        fn insert_hook_proceeds_without_the_injected_failure() {
            let run_root = new_run_root("cmdq-insert-hook-control");

            let output = run_child(&run_root, CHILD_ENV, CHILD_TEST, MESSAGE_SIZE, None);
            let log = child_log(&run_root, LOG_PREFIX);

            assert_eq!(
                output.status.code(),
                Some(0),
                "control child did not finish normally: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            assert!(
                !log.contains("fatal:"),
                "control child reported a fatal without an injected failure:\n{log}",
            );
            assert!(
                run_root.join(PROCEEDED).is_file(),
                "control child never finished the hook",
            );

            std::fs::remove_dir_all(&run_root)
                .expect("failed to clean the insert-hook allocation directory");
        }

        fn prove_fatal(case: &str, fail_size: usize, expected_fatal: &str) {
            let run_root = new_run_root(case);
            let preload = compile_interposer(&run_root);

            let output = run_child(&run_root, CHILD_ENV, CHILD_TEST, fail_size, Some(&preload));
            let log = child_log(&run_root, LOG_PREFIX);

            assert_eq!(
                output.status.code(),
                Some(1),
                "{case} refused allocation did not exit like fatal: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            let child_stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                !child_stderr.contains("memory allocation of"),
                "{case} aborted in the allocator instead of exiting like fatal:\n{child_stderr}",
            );
            assert_timestamped_fatal(&log, expected_fatal);
            assert!(
                !run_root.join(PROCEEDED).exists(),
                "{case} finished the hook after a refused allocation",
            );

            std::fs::remove_dir_all(&run_root)
                .expect("failed to clean the insert-hook allocation directory");
        }

        #[test]
        fn allocation_failure_child() {
            if std::env::var_os(CHILD_ENV).is_none() {
                return;
            }
            unsafe {
                log_add_level();
                log_open(c"cmdq-insert-hook-allocation".as_ptr());
            }

            let mut text = Vec::with_capacity(2 * MESSAGE_SIZE);
            text.resize(MESSAGE_SIZE, b'x');

            unsafe {
                let (item, command, args) = hook_item(0);
                arm_interposer();
                cmdq_insert_hook(core::ptr::null_mut(), item, core::ptr::null_mut(), |name| {
                    name.bytes(&text)
                });
                std::fs::write(PROCEEDED, b"1")
                    .expect("failed to record insert-hook allocation progress");
                free_hook_item(item, command, args);
            }
        }
    }

    mod print_allocation {
        //! Exit behaviour of the command print path when its message cannot be allocated.
        //!
        //! The print path builds a whole message before any of it reaches a client, so a
        //! refused allocation has to end the process the way tmux's `fatal` does instead
        //! of printing part of a line or aborting on an infallible append. That is a
        //! process-level fact, so every case re-runs this test binary as a child under a
        //! `malloc` interposer that refuses exactly the one reservation under test, and
        //! reads the outcome back from the exit status and the child's own log.
        //!
        //! Two sites carry the contract and are driven separately:
        //!
        //! - the composed path, where [`cmdq_print_fmt`] assembles a message;
        //! - the copied path, where [`server_client_print`] makes the terminated copy that every sink below
        //!   it reads as a C string.
        //!
        //! What the log proves is that nothing reached the sink: `server_client_print`
        //! logs the message it is about to hand on, so an abandoned message must leave
        //! no such line. The negative control runs the same children without the
        //! interposer, where that line does appear.

        use std::path::{Path, PathBuf};
        use std::process::{Command, Output};

        use crate::app::log::{log_add_level, log_open};
        use crate::app::server_client::server_client_print;
        use crate::command::cmd_queue::{cmdq_item, cmdq_print_fmt};

        /// Byte count of the single reservation the interposer refuses. Both sites are
        /// driven to request exactly this many bytes; it is odd and unusual so that no
        /// unrelated allocation in the child matches it.
        const FAILURE_SIZE: usize = 6151;

        /// Leading text of every payload, so the log line the sink would have produced
        /// is recognisable.
        const MARKER: &str = "print-allocation-marker";

        const CHILD_ENV: &str = "SOMA_PRINT_ALLOC_FAILURE_CHILD";
        const COMPOSED_CHILD: &str = "command::cmd_queue::tests::print_allocation::composed_message_allocation_failure_child";
        const COPIED_CHILD: &str =
            "command::cmd_queue::tests::print_allocation::copied_message_allocation_failure_child";

        #[test]
        fn composed_message_allocation_failure_exits_like_fatal() {
            let run_root = new_run_root("composed");
            let preload = compile_interposer(&run_root);

            let output = run_child(&run_root, COMPOSED_CHILD, Some(&preload));
            let log = child_log(&run_root);

            assert_fatal_exit(&output, &log);
            // `xvasprintf` is what the fixed C tmux reported for this same failure.
            assert_timestamped_fatal(&log, "fatal: Cannot allocate memory: xvasprintf");
            assert_nothing_reached_the_sink(&output, &log);

            std::fs::remove_dir_all(&run_root)
                .expect("failed to clean composed print failure directory");
        }

        #[test]
        fn copied_message_allocation_failure_exits_like_fatal() {
            let run_root = new_run_root("copied");
            let preload = compile_interposer(&run_root);

            let output = run_child(&run_root, COPIED_CHILD, Some(&preload));
            let log = child_log(&run_root);

            assert_fatal_exit(&output, &log);
            assert_timestamped_fatal(&log, "fatal: Cannot allocate memory: out of memory");
            assert_nothing_reached_the_sink(&output, &log);

            std::fs::remove_dir_all(&run_root)
                .expect("failed to clean copied print failure directory");
        }

        /// Negative control: the same children and the same payloads with only the
        /// refused reservation removed. Both messages then reach the sink, so the fatal
        /// exits above are attributable to the injected failure rather than to the
        /// payload, the null client or the child harness.
        #[test]
        fn print_paths_reach_the_sink_without_the_injected_failure() {
            for (case, child) in [("composed", COMPOSED_CHILD), ("copied", COPIED_CHILD)] {
                let run_root = new_run_root(&format!("control-{case}"));

                let output = run_child(&run_root, child, None);
                let log = child_log(&run_root);

                assert_eq!(
                    output.status.code(),
                    Some(0),
                    "{case} control child did not finish normally: {}\n{log}",
                    output.status,
                );
                assert!(
                    !log.contains("fatal:"),
                    "{case} control child reported a fatal without an injected failure:\n{log}",
                );
                assert!(
                    log.contains(&format!("server_client_print: {MARKER}")),
                    "{case} control child never handed a message to the sink:\n{log}",
                );

                std::fs::remove_dir_all(&run_root)
                    .expect("failed to clean control print failure directory");
            }
        }

        fn assert_fatal_exit(output: &Output, log: &str) {
            assert_eq!(
                output.status.code(),
                Some(1),
                "refused allocation did not exit like fatal: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
        }

        /// The diagnostic has to keep the timestamped shape of every other log line, not
        /// just carry the right text.
        fn assert_timestamped_fatal(log: &str, expected: &str) {
            let line = log
                .lines()
                .find(|line| line.ends_with(expected))
                .unwrap_or_else(|| panic!("no {expected:?} line in child log:\n{log}"));
            let (timestamp, text) = line
                .split_once(' ')
                .unwrap_or_else(|| panic!("fatal line has no timestamp: {line:?}"));
            let (seconds, microseconds) = timestamp
                .split_once('.')
                .unwrap_or_else(|| panic!("fatal timestamp is not seconds.microseconds: {line:?}"));
            assert!(
                !seconds.is_empty() && seconds.bytes().all(|byte| byte.is_ascii_digit()),
                "fatal timestamp has no seconds: {line:?}",
            );
            assert!(
                microseconds.len() == 6 && microseconds.bytes().all(|byte| byte.is_ascii_digit()),
                "fatal timestamp has no six-digit microseconds: {line:?}",
            );
            assert_eq!(text, expected, "unexpected fatal text");
        }

        fn assert_nothing_reached_the_sink(output: &Output, log: &str) {
            assert!(
                !log.contains("server_client_print"),
                "an abandoned message still reached the sink:\n{log}",
            );
            for (stream, bytes) in [("stdout", &output.stdout), ("stderr", &output.stderr)] {
                assert!(
                    !String::from_utf8_lossy(bytes).contains(MARKER),
                    "an abandoned message leaked to {stream}:\n{}",
                    String::from_utf8_lossy(bytes),
                );
            }
        }

        fn new_run_root(case: &str) -> PathBuf {
            let run_root = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("_ref/tmp")
                .join(format!(
                    "print-allocation-failure-{case}-{}",
                    std::process::id()
                ));
            std::fs::create_dir_all(&run_root)
                .expect("failed to create print failure test directory");
            run_root
        }

        fn compile_interposer(run_root: &Path) -> PathBuf {
            let preload = run_root.join("print-allocation-failure.so");
            let compile = Command::new("/usr/bin/timeout")
                .args([
                    "--kill-after=1s",
                    "10s",
                    "cc",
                    "-shared",
                    "-fPIC",
                    "-Werror",
                ])
                .arg(format!("-DPRINT_ALLOCATION_FAILURE_SIZE={FAILURE_SIZE}"))
                .arg(
                    Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join("tests/fixtures/print_allocation_failure.c"),
                )
                .arg("-o")
                .arg(&preload)
                .output()
                .expect("failed to launch cc for the print allocation interposer");
            assert!(
                compile.status.success(),
                "failed to compile the print allocation interposer:\n{}",
                String::from_utf8_lossy(&compile.stderr),
            );
            preload
        }

        fn run_child(run_root: &Path, child_test: &str, preload: Option<&Path>) -> Output {
            let executable = std::env::current_exe().expect("missing current unit-test executable");
            let mut child = Command::new("/usr/bin/timeout");
            child
                .args(["--signal=TERM", "--kill-after=1s", "5s"])
                .arg(executable)
                .args(["--exact", child_test, "--nocapture", "--test-threads=1"])
                .env(CHILD_ENV, "1")
                // The fatal text quotes strerror, which is locale dependent.
                .env("LC_ALL", "C")
                .current_dir(run_root);
            if let Some(preload) = preload {
                child.env("LD_PRELOAD", preload);
            }
            child
                .output()
                .expect("failed to launch print failure child")
        }

        /// The child's log, or an empty string when the run produced none.
        fn child_log(run_root: &Path) -> String {
            std::fs::read_dir(run_root)
                .expect("failed to inspect print failure test directory")
                .map(|entry| {
                    entry
                        .expect("failed to inspect print failure artifact")
                        .path()
                })
                .find(|path| {
                    path.file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| name.starts_with("tmux-print-allocation-"))
                })
                .map(|path| {
                    std::fs::read_to_string(path).expect("failed to read print failure log")
                })
                .unwrap_or_default()
        }

        /// Gives the child somewhere to write, since `fatal` and the sink's own log line
        /// both go to the log file rather than to a standard stream.
        fn open_child_log() {
            unsafe {
                log_add_level();
                log_open(c"print-allocation".as_ptr());
            }
        }

        /// Builds a payload of `length` bytes that starts with [`MARKER`].
        ///
        /// The buffer is given spare capacity up front so its own allocation never
        /// matches the refused size.
        fn payload(length: usize) -> Vec<u8> {
            let mut bytes = Vec::with_capacity(2 * FAILURE_SIZE);
            bytes.extend_from_slice(MARKER.as_bytes());
            bytes.resize(length, b'x');
            bytes
        }

        #[test]
        fn composed_message_allocation_failure_child() {
            if std::env::var_os(CHILD_ENV).is_none() {
                return;
            }
            open_child_log();

            // An empty writer reserves exactly what the first append asks for, so the
            // payload goes in first to make the refused size predictable. The appends
            // after it must be dropped rather than resurrect a partial message.
            let message = payload(FAILURE_SIZE);
            let mut item: cmdq_item = unsafe { core::mem::zeroed() };
            unsafe {
                cmdq_print_fmt(&raw mut item, |writer| {
                    writer.bytes(&message);
                    write!(writer, " [{FAILURE_SIZE}]");
                });
            }
        }

        #[test]
        fn copied_message_allocation_failure_child() {
            if std::env::var_os(CHILD_ENV).is_none() {
                return;
            }
            open_child_log();

            // The copy carries a terminator, so it reserves one byte more than the
            // message it was handed. A null client keeps the case to the copy itself.
            let message = payload(FAILURE_SIZE - 1);
            unsafe { server_client_print(std::ptr::null_mut(), 1, &message) };
        }
    }
}
