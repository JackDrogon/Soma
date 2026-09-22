use crate::app::core::CoreHandle;
pub use crate::app::server_client::{client, key_event};
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_parse::{cmd_parse_input, cmd_parse_result, cmd_parse_status};
use crate::command::cmd_queue::{
    cmdq_add_formats, cmdq_append, cmdq_error_fmt, cmdq_free_state, cmdq_get_client,
    cmdq_get_command, cmdq_get_event, cmdq_get_target, cmdq_insert_after, cmdq_new_state,
    cmdq_running,
};
use crate::events::payload::{
    event_payload_add_formats, event_payload_create, event_payload_get_client,
    event_payload_get_pointer, event_payload_get_target, event_payload_set_client,
    event_payload_set_int, event_payload_set_pane, event_payload_set_pointer,
    event_payload_set_session, event_payload_set_string, event_payload_set_target,
    event_payload_set_window,
};
use crate::events::{events_add_sink, events_fire, events_remove_sink};
use crate::format::{
    format_add, format_create_defaults, format_create_no_jobs, format_expand, format_free,
    format_log_debug, format_merge,
};
use crate::platform::libc_bindings::{free, memset, strcmp};

pub use crate::command::arguments::cmd_list;
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::config::options::options;
pub use crate::format::format_tree;
pub use crate::mux::session::session;
pub use crate::mux::window::{window, window_pane, winlink};

pub use crate::config::options::options_entry;

pub use crate::config::options::{options_array_item, options_table_entry, options_value};
use crate::config::options_table::options_table;

pub use crate::events::events_sink;
use crate::events::monitor::{
    monitor_add, monitor_create_session, monitor_destroy, monitor_get_fire_count,
    monitor_get_fire_time,
};
pub use crate::events::monitor::{monitor_change, monitor_set, monitor_type};
pub use crate::events::payload::event_payload;

pub use crate::command::cmd_queue::cmdq_state;

unsafe extern "C" {
    unsafe fn xcalloc(_: size_t, _: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xstrdup(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    unsafe fn xasprintf(
        _: *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    static mut global_s_options: *mut options;
    unsafe fn options_name(_: *mut options_entry) -> *const ::core::ffi::c_char;
    unsafe fn options_get_monitor_data(_: *mut options_entry) -> *mut ::core::ffi::c_void;
    unsafe fn options_set_monitor_data(_: *mut options_entry, _: *mut ::core::ffi::c_void);
    unsafe fn options_hook_fired(_: *mut options_entry);
    unsafe fn options_get_only(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> *mut options_entry;
    unsafe fn options_get(_: *mut options, _: *const ::core::ffi::c_char) -> *mut options_entry;
    unsafe fn options_array_first(_: *mut options_entry) -> *mut options_array_item;
    unsafe fn options_array_next(_: *mut options_array_item) -> *mut options_array_item;
    unsafe fn options_array_item_value(_: *mut options_array_item) -> *mut options_value;
    unsafe fn options_search(_: *const ::core::ffi::c_char) -> *const options_table_entry;
    unsafe fn options_get_string(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> *const ::core::ffi::c_char;
    unsafe fn options_set_string(
        _: *mut options,
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_int,
        _: *const ::core::ffi::c_char,
        ...
    ) -> *mut options_entry;
    unsafe fn cmd_find_clear_state(_: *mut cmd_find_state, _: ::core::ffi::c_int);
    unsafe fn cmd_find_empty_state(_: *mut cmd_find_state) -> ::core::ffi::c_int;
    unsafe fn cmd_find_valid_state(_: *mut cmd_find_state) -> ::core::ffi::c_int;
    unsafe fn cmd_find_copy_state(_: *mut cmd_find_state, _: *mut cmd_find_state);
    unsafe fn cmd_find_from_session(_: *mut cmd_find_state, _: *mut session, _: ::core::ffi::c_int);
    unsafe fn cmd_find_from_winlink(_: *mut cmd_find_state, _: *mut winlink, _: ::core::ffi::c_int);
    unsafe fn cmd_find_from_winlink_pane(
        _: *mut cmd_find_state,
        _: *mut winlink,
        _: *mut window_pane,
        _: ::core::ffi::c_int,
    );
    unsafe fn cmd_find_from_pane(
        _: *mut cmd_find_state,
        _: *mut window_pane,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn cmd_find_from_nothing(
        _: *mut cmd_find_state,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn cmd_list_print(_: *const cmd_list, _: ::core::ffi::c_int)
    -> *mut ::core::ffi::c_char;
    unsafe fn cmd_parse_from_string(
        _: *const ::core::ffi::c_char,
        _: *mut cmd_parse_input,
    ) -> *mut cmd_parse_result;
    unsafe fn cmdq_get_flags(_: *mut cmdq_item) -> ::core::ffi::c_int;
    unsafe fn log_get_level() -> ::core::ffi::c_int;
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
}
pub use crate::platform::libc_bindings::{size_t, time_t, u_int};

#[derive(Copy, Clone)]
#[repr(C)]
pub struct hooks_event {
    pub name: *mut ::core::ffi::c_char,
    pub sink: *mut events_sink,
    pub entry: C2Rust_Unnamed_35,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_35 {
    pub tqe_next: *mut hooks_event,
    pub tqe_prev: *mut *mut hooks_event,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct hooks_events {
    pub tqh_first: *mut hooks_event,
    pub tqh_last: *mut *mut hooks_event,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct hooks_data {
    pub name: *const ::core::ffi::c_char,
    pub fs: cmd_find_state,
    pub formats: *mut format_tree,
    pub oo: *mut options,
    pub client: *mut client,
    pub expand: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct hooks_monitor {
    pub oo: *mut options,
    pub set: *mut monitor_set,
    pub sink: *mut events_sink,
    pub fs: cmd_find_state,
    pub r#type: monitor_type,
    pub id: ::core::ffi::c_int,
    pub format: *mut ::core::ffi::c_char,
}
pub use crate::platform::libc_bindings::NULL;
pub const CMDQ_STATE_NOHOOKS: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const OPTIONS_TABLE_IS_HOOK: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const FORMAT_NOJOBS: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const FORMAT_NONE: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
static mut hooks_events: hooks_events = hooks_events {
    tqh_first: ::core::ptr::null_mut::<hooks_event>(),
    tqh_last: ::core::ptr::null_mut::<*mut hooks_event>(),
};
unsafe extern "C" fn hooks_insert_one(
    mut item: *mut cmdq_item,
    mut hd: *mut hooks_data,
    mut cmdlist: *mut cmd_list,
    mut state: *mut cmdq_state,
) -> *mut cmdq_item {
    let mut new_item: *mut cmdq_item = ::core::ptr::null_mut::<cmdq_item>();
    let mut s: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if cmdlist.is_null() {
        return item;
    }
    if log_get_level() != 0 as ::core::ffi::c_int {
        s = cmd_list_print(cmdlist, 0 as ::core::ffi::c_int);
        log_debug(
            b"%s: hook %s is: %s\0".as_ptr() as *const ::core::ffi::c_char,
            b"hooks_insert_one\0".as_ptr() as *const ::core::ffi::c_char,
            (*hd).name,
            s,
        );
        free(s as *mut ::core::ffi::c_void);
    }
    new_item = cmdq_get_command(cmdlist, state);
    if !item.is_null() {
        return cmdq_insert_after(item, new_item);
    }
    return cmdq_append(::core::ptr::null_mut::<client>(), new_item);
}
unsafe fn hooks_parse(
    core: Option<CoreHandle>,
    mut hd: *mut hooks_data,
    mut fs: *mut cmd_find_state,
    mut value: *const ::core::ffi::c_char,
) -> *mut cmd_parse_result {
    let mut pr: *mut cmd_parse_result = ::core::ptr::null_mut::<cmd_parse_result>();
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if (*hd).expand == 0 {
        return cmd_parse_from_string(value, ::core::ptr::null_mut::<cmd_parse_input>());
    }
    ft = format_create_defaults(
        core.expect("expanded hook missing core handle"),
        ::core::ptr::null_mut::<cmdq_item>(),
        (*hd).client,
        (*fs).s,
        (*fs).wl,
        (*fs).wp,
    );
    if !(*hd).formats.is_null() {
        format_merge(ft, (*hd).formats);
    }
    expanded = format_expand(ft, value);
    format_free(ft);
    pr = cmd_parse_from_string(expanded, ::core::ptr::null_mut::<cmd_parse_input>());
    free(expanded as *mut ::core::ffi::c_void);
    return pr;
}
unsafe fn hooks_insert(
    core: Option<CoreHandle>,
    mut item: *mut cmdq_item,
    mut hd: *mut hooks_data,
) {
    let mut fs: cmd_find_state = cmd_find_state {
        flags: 0,
        current: ::core::ptr::null_mut::<cmd_find_state>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        w: ::core::ptr::null_mut::<window>(),
        wp: ::core::ptr::null_mut::<window_pane>(),
        idx: 0,
    };
    let mut oo: *mut options = ::core::ptr::null_mut::<options>();
    let mut state: *mut cmdq_state = ::core::ptr::null_mut::<cmdq_state>();
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    let mut a: *mut options_array_item = ::core::ptr::null_mut::<options_array_item>();
    let mut cmdlist: *mut cmd_list = ::core::ptr::null_mut::<cmd_list>();
    let mut value: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut pr: *mut cmd_parse_result = ::core::ptr::null_mut::<cmd_parse_result>();
    log_debug(
        b"%s: inserting hook %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"hooks_insert\0".as_ptr() as *const ::core::ffi::c_char,
        (*hd).name,
    );
    cmd_find_clear_state(&raw mut fs, 0 as ::core::ffi::c_int);
    if cmd_find_empty_state(&raw mut (*hd).fs) != 0 || cmd_find_valid_state(&raw mut (*hd).fs) == 0
    {
        cmd_find_from_nothing(&raw mut fs, 0 as ::core::ffi::c_int);
    } else {
        cmd_find_copy_state(&raw mut fs, &raw mut (*hd).fs);
    }
    if !(*hd).oo.is_null() {
        oo = (*hd).oo;
        o = options_get_only(oo, (*hd).name);
    } else {
        if fs.s.is_null() {
            oo = global_s_options;
        } else {
            oo = (*fs.s).options;
        }
        o = options_get(oo, (*hd).name);
        if o.is_null() && !fs.wp.is_null() {
            oo = (*fs.wp).options;
            o = options_get(oo, (*hd).name);
        }
        if o.is_null() && !fs.wl.is_null() {
            oo = (*(*fs.wl).window).options;
            o = options_get(oo, (*hd).name);
        }
    }
    if o.is_null() {
        log_debug(
            b"%s: hook %s not found\0".as_ptr() as *const ::core::ffi::c_char,
            b"hooks_insert\0".as_ptr() as *const ::core::ffi::c_char,
            (*hd).name,
        );
        return;
    }
    options_hook_fired(o);
    if item.is_null() {
        state = cmdq_new_state(
            &raw mut fs,
            ::core::ptr::null_mut::<key_event>(),
            CMDQ_STATE_NOHOOKS,
        );
    } else {
        state = cmdq_new_state(&raw mut fs, cmdq_get_event(item), CMDQ_STATE_NOHOOKS);
    }
    cmdq_add_formats(state, (*hd).formats);
    if *(*hd).name as ::core::ffi::c_int == '@' as ::core::ffi::c_int {
        value = options_get_string(oo, (*hd).name);
        pr = hooks_parse(core, hd, &raw mut fs, value);
        match (*pr).status {
            cmd_parse_status::CMD_PARSE_ERROR => {
                log_debug(
                    b"%s: can't parse hook %s: %s\0".as_ptr() as *const ::core::ffi::c_char,
                    b"hooks_insert\0".as_ptr() as *const ::core::ffi::c_char,
                    (*hd).name,
                    (*pr).error,
                );
                free((*pr).error as *mut ::core::ffi::c_void);
            }
            cmd_parse_status::CMD_PARSE_SUCCESS => {
                hooks_insert_one(item, hd, (*pr).cmdlist, state);
            }
            _ => {}
        }
    } else {
        a = options_array_first(o);
        while !a.is_null() {
            if (*hd).expand != 0 {
                value = (*options_array_item_value(a)).string;
                pr = hooks_parse(core, hd, &raw mut fs, value);
                match (*pr).status {
                    cmd_parse_status::CMD_PARSE_ERROR => {
                        if !(*pr).error.is_null() {
                            cmdq_error_fmt(item, |message| message.c_str((*pr).error));
                        }
                    }
                    cmd_parse_status::CMD_PARSE_SUCCESS => {
                        item = hooks_insert_one(item, hd, (*pr).cmdlist, state);
                    }
                    _ => {}
                }
            } else {
                cmdlist = (*options_array_item_value(a)).cmdlist;
                item = hooks_insert_one(item, hd, cmdlist, state);
            }
            a = options_array_next(a);
        }
    }
    cmdq_free_state(state);
}
unsafe fn hooks_insert_event(
    core: Option<CoreHandle>,
    mut item: *mut cmdq_item,
    mut name: *const ::core::ffi::c_char,
    mut ep: *mut event_payload,
    mut oo: *mut options,
    mut expand: ::core::ffi::c_int,
) {
    let mut hd: hooks_data = hooks_data {
        name: ::core::ptr::null::<::core::ffi::c_char>(),
        fs: cmd_find_state {
            flags: 0,
            current: ::core::ptr::null_mut::<cmd_find_state>(),
            s: ::core::ptr::null_mut::<session>(),
            wl: ::core::ptr::null_mut::<winlink>(),
            w: ::core::ptr::null_mut::<window>(),
            wp: ::core::ptr::null_mut::<window_pane>(),
            idx: 0,
        },
        formats: ::core::ptr::null_mut::<format_tree>(),
        oo: ::core::ptr::null_mut::<options>(),
        client: ::core::ptr::null_mut::<client>(),
        expand: 0,
    };
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    if !item.is_null() && cmdq_get_flags(item) & CMDQ_STATE_NOHOOKS != 0 {
        return;
    }
    c = event_payload_get_client(ep, b"client\0".as_ptr() as *const ::core::ffi::c_char);
    ft = format_create_no_jobs(c, item, FORMAT_NONE, FORMAT_NOJOBS);
    event_payload_add_formats(ep, ft, b"hook_\0".as_ptr() as *const ::core::ffi::c_char);
    format_add(
        ft,
        b"hook\0".as_ptr() as *const ::core::ffi::c_char,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        name,
    );
    format_log_debug(
        ft,
        b"hooks_insert_event\0".as_ptr() as *const ::core::ffi::c_char,
    );
    memset(
        &raw mut hd as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        ::core::mem::size_of::<hooks_data>(),
    );
    hd.name = name;
    cmd_find_clear_state(&raw mut hd.fs, 0 as ::core::ffi::c_int);
    event_payload_get_target(ep, &raw mut hd.fs);
    hd.formats = ft;
    hd.oo = oo;
    hd.client = c;
    hd.expand = expand;
    hooks_insert(core, item, &raw mut hd);
    format_free(ft);
}
unsafe extern "C" fn hooks_event_cb(
    mut name: *const ::core::ffi::c_char,
    mut ep: *mut event_payload,
    _sink_data: *mut ::core::ffi::c_void,
) {
    let mut item: *mut cmdq_item = ::core::ptr::null_mut::<cmdq_item>();
    if !event_payload_get_pointer(
        ep,
        b"_hooks_monitor\0".as_ptr() as *const ::core::ffi::c_char,
    )
    .is_null()
    {
        return;
    }
    item = event_payload_get_pointer(ep, b"_cmdq_item\0".as_ptr() as *const ::core::ffi::c_char)
        as *mut cmdq_item;
    if !item.is_null() {
        hooks_insert_event(
            None,
            item,
            name,
            ep,
            ::core::ptr::null_mut::<options>(),
            0 as ::core::ffi::c_int,
        );
        return;
    }
    item = cmdq_running(::core::ptr::null_mut::<client>());
    if item.is_null() || !cmdq_get_flags(item) & CMDQ_STATE_NOHOOKS != 0 {
        hooks_insert_event(
            None,
            ::core::ptr::null_mut::<cmdq_item>(),
            name,
            ep,
            ::core::ptr::null_mut::<options>(),
            0 as ::core::ffi::c_int,
        );
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hooks_add_event(mut name: *const ::core::ffi::c_char) {
    let mut he: *mut hooks_event = ::core::ptr::null_mut::<hooks_event>();
    he = hooks_events.tqh_first;
    while !he.is_null() {
        if strcmp((*he).name, name) == 0 as ::core::ffi::c_int {
            return;
        }
        he = (*he).entry.tqe_next;
    }
    he = xcalloc(1 as size_t, ::core::mem::size_of::<hooks_event>()) as *mut hooks_event;
    (*he).name = xstrdup(name);
    (*he).sink = events_add_sink(
        name,
        Some(
            hooks_event_cb
                as unsafe extern "C" fn(
                    *const ::core::ffi::c_char,
                    *mut event_payload,
                    *mut ::core::ffi::c_void,
                ) -> (),
        ),
        NULL,
    );
    (*he).entry.tqe_next = ::core::ptr::null_mut::<hooks_event>();
    (*he).entry.tqe_prev = hooks_events.tqh_last;
    *hooks_events.tqh_last = he;
    hooks_events.tqh_last = &raw mut (*he).entry.tqe_next;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hooks_is_event(
    mut name: *const ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut he: *mut hooks_event = ::core::ptr::null_mut::<hooks_event>();
    he = hooks_events.tqh_first;
    while !he.is_null() {
        if strcmp((*he).name, name) == 0 as ::core::ffi::c_int {
            return 1 as ::core::ffi::c_int;
        }
        he = (*he).entry.tqe_next;
    }
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hooks_valid_event_name(
    mut name: *const ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut oe: *const options_table_entry = ::core::ptr::null::<options_table_entry>();
    if *name as ::core::ffi::c_int == '@' as ::core::ffi::c_int {
        return 1 as ::core::ffi::c_int;
    }
    oe = options_search(name);
    return (!oe.is_null() && (*oe).flags & OPTIONS_TABLE_IS_HOOK != 0) as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hooks_build_events() {
    let mut oe: *const options_table_entry = ::core::ptr::null::<options_table_entry>();
    oe = &raw const options_table as *const options_table_entry;
    while !(*oe).name.is_null() {
        if (*oe).flags & OPTIONS_TABLE_IS_HOOK != 0 {
            hooks_add_event((*oe).name);
        }
        oe = oe.offset(1);
    }
}
pub(crate) unsafe fn hooks_run(
    core: CoreHandle,
    mut item: *mut cmdq_item,
    mut name: *const ::core::ffi::c_char,
) {
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut hd: hooks_data = hooks_data {
        name: ::core::ptr::null::<::core::ffi::c_char>(),
        fs: cmd_find_state {
            flags: 0,
            current: ::core::ptr::null_mut::<cmd_find_state>(),
            s: ::core::ptr::null_mut::<session>(),
            wl: ::core::ptr::null_mut::<winlink>(),
            w: ::core::ptr::null_mut::<window>(),
            wp: ::core::ptr::null_mut::<window_pane>(),
            idx: 0,
        },
        formats: ::core::ptr::null_mut::<format_tree>(),
        oo: ::core::ptr::null_mut::<options>(),
        client: ::core::ptr::null_mut::<client>(),
        expand: 0,
    };
    hd.name = name;
    cmd_find_copy_state(&raw mut hd.fs, target);
    hd.client = cmdq_get_client(item);
    hd.formats = format_create_no_jobs(
        ::core::ptr::null_mut::<client>(),
        ::core::ptr::null_mut::<cmdq_item>(),
        0 as ::core::ffi::c_int,
        FORMAT_NOJOBS,
    );
    format_add(
        hd.formats,
        b"hook\0".as_ptr() as *const ::core::ffi::c_char,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        name,
    );
    format_log_debug(
        hd.formats,
        b"hooks_run\0".as_ptr() as *const ::core::ffi::c_char,
    );
    hooks_insert(Some(core), item, &raw mut hd);
    format_free(hd.formats);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hooks_monitor_free(mut data: *mut ::core::ffi::c_void) {
    let mut hm: *mut hooks_monitor = data as *mut hooks_monitor;
    events_remove_sink((*hm).sink);
    monitor_destroy((*hm).set);
    free((*hm).format as *mut ::core::ffi::c_void);
    free(hm as *mut ::core::ffi::c_void);
}
pub(crate) unsafe fn hooks_monitor_remove(
    mut oo: *mut options,
    mut name: *const ::core::ffi::c_char,
) {
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    let mut hm: *mut hooks_monitor = ::core::ptr::null_mut::<hooks_monitor>();
    o = options_get_only(oo, name);
    if o.is_null() {
        return;
    }
    hm = options_get_monitor_data(o) as *mut hooks_monitor;
    if !hm.is_null() {
        options_set_monitor_data(o, NULL);
        hooks_monitor_free(hm as *mut ::core::ffi::c_void);
    }
}
unsafe extern "C" fn hooks_monitor_hook_cb(
    mut name: *const ::core::ffi::c_char,
    mut ep: *mut event_payload,
    mut sink_data: *mut ::core::ffi::c_void,
) {
    let mut hm: *mut hooks_monitor = sink_data as *mut hooks_monitor;
    if event_payload_get_pointer(
        ep,
        b"_hooks_monitor\0".as_ptr() as *const ::core::ffi::c_char,
    ) == hm as *mut ::core::ffi::c_void
    {
        hooks_insert_event(
            Some((*(*hm).set).core),
            cmdq_running(::core::ptr::null_mut::<client>()),
            name,
            ep,
            (*hm).oo,
            1 as ::core::ffi::c_int,
        );
    }
}
unsafe extern "C" fn hooks_monitor_cb(
    mut change: *mut monitor_change,
    mut data: *mut ::core::ffi::c_void,
) {
    let mut hm: *mut hooks_monitor = data as *mut hooks_monitor;
    let mut ep: *mut event_payload = ::core::ptr::null_mut::<event_payload>();
    let mut wl: *mut winlink = (*change).wl;
    let mut wp: *mut window_pane = (*change).wp;
    let mut fs: cmd_find_state = cmd_find_state {
        flags: 0,
        current: ::core::ptr::null_mut::<cmd_find_state>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        w: ::core::ptr::null_mut::<window>(),
        wp: ::core::ptr::null_mut::<window_pane>(),
        idx: 0,
    };
    ep = event_payload_create();
    event_payload_set_pointer(
        ep,
        b"_hooks_monitor\0".as_ptr() as *const ::core::ffi::c_char,
        data,
        None,
    );
    cmd_find_clear_state(&raw mut fs, 0 as ::core::ffi::c_int);
    if !wl.is_null() && !wp.is_null() && (*wp).window == (*wl).window {
        cmd_find_from_winlink_pane(&raw mut fs, wl, wp, 0 as ::core::ffi::c_int);
    } else if !wl.is_null() {
        cmd_find_from_winlink(&raw mut fs, wl, 0 as ::core::ffi::c_int);
    } else if !wp.is_null() {
        cmd_find_from_pane(&raw mut fs, wp, 0 as ::core::ffi::c_int);
    } else if !(*change).s.is_null() {
        cmd_find_from_session(&raw mut fs, (*change).s, 0 as ::core::ffi::c_int);
    } else {
        cmd_find_copy_state(&raw mut fs, &raw mut (*hm).fs);
    }
    event_payload_set_target(ep, &raw mut fs);
    if !(*change).value.is_null() {
        event_payload_set_string(
            ep,
            b"value\0".as_ptr() as *const ::core::ffi::c_char,
            b"%s\0".as_ptr() as *const ::core::ffi::c_char,
            (*change).value,
        );
    } else {
        event_payload_set_string(
            ep,
            b"value\0".as_ptr() as *const ::core::ffi::c_char,
            b"%s\0".as_ptr() as *const ::core::ffi::c_char,
            b"\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    if !(*change).last.is_null() {
        event_payload_set_string(
            ep,
            b"last\0".as_ptr() as *const ::core::ffi::c_char,
            b"%s\0".as_ptr() as *const ::core::ffi::c_char,
            (*change).last,
        );
    } else {
        event_payload_set_string(
            ep,
            b"last\0".as_ptr() as *const ::core::ffi::c_char,
            b"%s\0".as_ptr() as *const ::core::ffi::c_char,
            b"\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    if !(*change).c.is_null() {
        event_payload_set_client(
            ep,
            b"client\0".as_ptr() as *const ::core::ffi::c_char,
            (*change).c,
        );
    }
    if !(*change).s.is_null() {
        event_payload_set_session(
            ep,
            b"session\0".as_ptr() as *const ::core::ffi::c_char,
            (*change).s,
        );
    }
    if !wl.is_null() {
        if (*change).s.is_null() {
            event_payload_set_session(
                ep,
                b"session\0".as_ptr() as *const ::core::ffi::c_char,
                (*wl).session,
            );
        }
        event_payload_set_window(
            ep,
            b"window\0".as_ptr() as *const ::core::ffi::c_char,
            (*wl).window,
        );
        event_payload_set_int(
            ep,
            b"window_index\0".as_ptr() as *const ::core::ffi::c_char,
            (*wl).idx,
        );
    }
    if !wp.is_null() {
        event_payload_set_pane(ep, b"pane\0".as_ptr() as *const ::core::ffi::c_char, wp);
        if wl.is_null() {
            event_payload_set_window(
                ep,
                b"window\0".as_ptr() as *const ::core::ffi::c_char,
                (*wp).window,
            );
        }
    }
    events_fire((*change).name, ep);
}
pub(crate) unsafe fn hooks_monitor_add(
    core: CoreHandle,
    _item: *mut cmdq_item,
    mut oo: *mut options,
    mut name: *const ::core::ffi::c_char,
    mut r#type: monitor_type,
    mut id: ::core::ffi::c_int,
    mut format: *const ::core::ffi::c_char,
    mut flags: ::core::ffi::c_int,
    mut fs: *mut cmd_find_state,
    mut s: *mut session,
) {
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    let mut hm: *mut hooks_monitor = ::core::ptr::null_mut::<hooks_monitor>();
    hooks_monitor_remove(oo, name);
    o = options_get_only(oo, name);
    if o.is_null() {
        o = options_set_string(
            oo,
            name,
            0 as ::core::ffi::c_int,
            b"%s\0".as_ptr() as *const ::core::ffi::c_char,
            b"\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    hm = xcalloc(1 as size_t, ::core::mem::size_of::<hooks_monitor>()) as *mut hooks_monitor;
    (*hm).oo = oo;
    cmd_find_copy_state(&raw mut (*hm).fs, fs);
    (*hm).r#type = r#type;
    (*hm).id = id;
    (*hm).format = xstrdup(format);
    (*hm).set = monitor_create_session(
        s,
        core,
        Some(
            hooks_monitor_cb
                as unsafe extern "C" fn(*mut monitor_change, *mut ::core::ffi::c_void) -> (),
        ),
        hm as *mut ::core::ffi::c_void,
    );
    (*hm).sink = events_add_sink(
        name,
        Some(
            hooks_monitor_hook_cb
                as unsafe extern "C" fn(
                    *const ::core::ffi::c_char,
                    *mut event_payload,
                    *mut ::core::ffi::c_void,
                ) -> (),
        ),
        hm as *mut ::core::ffi::c_void,
    );
    options_set_monitor_data(o, hm as *mut ::core::ffi::c_void);
    monitor_add((*hm).set, name, r#type, id, format, flags);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hooks_monitor_to_string(
    mut o: *mut options_entry,
) -> *mut ::core::ffi::c_char {
    let mut hm: *mut hooks_monitor = options_get_monitor_data(o) as *mut hooks_monitor;
    let mut name: *const ::core::ffi::c_char = options_name(o);
    let mut s: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if hm.is_null() {
        return ::core::ptr::null_mut::<::core::ffi::c_char>();
    }
    match (*hm).r#type {
        monitor_type::MONITOR_SESSION => {
            xasprintf(
                &raw mut s,
                b"%s::%s\0".as_ptr() as *const ::core::ffi::c_char,
                name,
                (*hm).format,
            );
        }
        monitor_type::MONITOR_PANE => {
            xasprintf(
                &raw mut s,
                b"%s:%%%d:%s\0".as_ptr() as *const ::core::ffi::c_char,
                name,
                (*hm).id,
                (*hm).format,
            );
        }
        monitor_type::MONITOR_ALL_PANES => {
            xasprintf(
                &raw mut s,
                b"%s:%%*:%s\0".as_ptr() as *const ::core::ffi::c_char,
                name,
                (*hm).format,
            );
        }
        monitor_type::MONITOR_WINDOW => {
            xasprintf(
                &raw mut s,
                b"%s:@%d:%s\0".as_ptr() as *const ::core::ffi::c_char,
                name,
                (*hm).id,
                (*hm).format,
            );
        }
        monitor_type::MONITOR_ALL_WINDOWS => {
            xasprintf(
                &raw mut s,
                b"%s:@*:%s\0".as_ptr() as *const ::core::ffi::c_char,
                name,
                (*hm).format,
            );
        }
        _ => {}
    }
    return s;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hooks_monitor_get(
    mut o: *mut options_entry,
    mut r#type: *mut monitor_type,
    mut id: *mut ::core::ffi::c_int,
    mut format: *mut *const ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut hm: *mut hooks_monitor = options_get_monitor_data(o) as *mut hooks_monitor;
    if hm.is_null() {
        return 0 as ::core::ffi::c_int;
    }
    *r#type = (*hm).r#type;
    *id = (*hm).id;
    *format = (*hm).format;
    return 1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hooks_monitor_get_fire_count(mut o: *mut options_entry) -> u_int {
    let mut hm: *mut hooks_monitor = options_get_monitor_data(o) as *mut hooks_monitor;
    if hm.is_null() {
        return 0 as u_int;
    }
    return monitor_get_fire_count((*hm).set, options_name(o));
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hooks_monitor_get_fire_time(mut o: *mut options_entry) -> time_t {
    let mut hm: *mut hooks_monitor = options_get_monitor_data(o) as *mut hooks_monitor;
    if hm.is_null() {
        return 0 as time_t;
    }
    return monitor_get_fire_time((*hm).set, options_name(o));
}
unsafe extern "C" fn c2rust_run_static_initializers() {
    hooks_events = hooks_events {
        tqh_first: ::core::ptr::null_mut::<hooks_event>(),
        tqh_last: &raw mut hooks_events.tqh_first,
    };
}
#[used]
#[cfg_attr(target_os = "linux", unsafe(link_section = ".init_array"))]
#[cfg_attr(target_os = "windows", unsafe(link_section = ".CRT$XIB"))]
#[cfg_attr(target_os = "macos", unsafe(link_section = "__DATA,__mod_init_func"))]
static INIT_ARRAY: [unsafe extern "C" fn(); 1] = [c2rust_run_static_initializers];
