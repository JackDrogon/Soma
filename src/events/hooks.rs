use crate::app::core::CoreHandle;
pub use crate::app::server_client::{client, key_event};
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_find::{
    cmd_find_clear_state, cmd_find_copy_state, cmd_find_empty_state, cmd_find_from_nothing,
    cmd_find_from_pane, cmd_find_from_session, cmd_find_from_winlink, cmd_find_from_winlink_pane,
    cmd_find_valid_state,
};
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
use crate::events::{
    events_add_hook_event, events_add_sink, events_fire, events_is_hook_event,
    events_out_of_memory, events_own_c_string, events_remove_sink,
};
use crate::format::{
    format_add, format_create_defaults, format_create_no_jobs, format_expand, format_free,
    format_log_debug, format_merge,
};
use crate::platform::libc_bindings::{free, memset};
use std::ffi::{CStr, CString};

pub use crate::command::arguments::cmd_list;
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::config::options::options;
pub use crate::format::format_tree;
pub use crate::mux::session::session;
pub use crate::mux::window::{window, window_pane, winlink};

pub use crate::config::options::options_entry;

use crate::config::options::{
    options_array_first, options_array_item_command, options_array_item_string, options_array_next,
    options_get, options_get_monitor_data, options_get_only, options_get_string,
    options_hook_fired, options_name, options_search, options_set_monitor_data, options_set_string,
};
pub use crate::config::options::{options_array_item, options_table_entry};
use crate::config::options_table::options_table;

pub use crate::events::events_sink;
use crate::events::monitor::{
    monitor_add, monitor_create_session, monitor_destroy, monitor_get_fire_count,
    monitor_get_fire_time,
};
pub use crate::events::monitor::{monitor_change, monitor_type};
pub use crate::events::payload::event_payload;
use crate::mux::model::MonitorKey;

pub use crate::command::cmd_queue::cmdq_state;

unsafe extern "C" {
    unsafe fn xasprintf(
        _: *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    static mut global_s_options: *mut options;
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
pub use crate::platform::libc_bindings::{time_t, u_int};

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
/// What a hook option owns while it monitors.
///
/// The option holds one of these through its untyped `monitor_data` slot, so
/// [`hooks_monitor_add`] leaks the box into that slot and
/// [`hooks_monitor_free`] is the sole place it is taken back and dropped. The
/// address handed to the monitor and sink callbacks is that box's, which is why
/// it must not move for as long as the option keeps it.
struct hooks_monitor {
    oo: *mut options,
    /// The monitor set this hook subscribes through, named by the role that
    /// owns it. Set once the monitor exists and taken when it is destroyed, so
    /// no teardown path can destroy it twice.
    monitor: Option<(CoreHandle, MonitorKey)>,
    sink: *mut events_sink,
    fs: cmd_find_state,
    r#type: monitor_type,
    id: ::core::ffi::c_int,
    /// The format this hook monitors. Callers read it as a borrowed C string
    /// through [`hooks_monitor_get`], which stays good until the hook is
    /// replaced or removed.
    format: CString,
}
pub use crate::platform::libc_bindings::NULL;
pub const CMDQ_STATE_NOHOOKS: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const OPTIONS_TABLE_IS_HOOK: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const FORMAT_NOJOBS: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const FORMAT_NONE: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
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
                value = options_array_item_string(a);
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
                cmdlist = options_array_item_command(a);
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
        |message| message.c_str(name),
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
unsafe fn hooks_event_cb(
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
/// Makes `name` a hook event, so firing it inserts whatever commands the
/// matching option holds.
///
/// tmux recorded the name in a list of its own beside the sink it registered.
/// The sink is that record now, so this keeps the list's one rule: a name
/// already known stays as it is, with nothing added a second time.
pub(crate) unsafe fn hooks_add_event(name: *const ::core::ffi::c_char) {
    events_add_hook_event(name, Some(hooks_event_cb));
}
pub(crate) unsafe fn hooks_is_event(name: *const ::core::ffi::c_char) -> ::core::ffi::c_int {
    events_is_hook_event(name) as ::core::ffi::c_int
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
pub(crate) unsafe fn hooks_build_events() {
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
        |message| message.c_str(name),
    );
    format_log_debug(
        hd.formats,
        b"hooks_run\0".as_ptr() as *const ::core::ffi::c_char,
    );
    hooks_insert(Some(core), item, &raw mut hd);
    format_free(hd.formats);
}
pub(crate) unsafe fn hooks_monitor_free(mut data: *mut ::core::ffi::c_void) {
    // The option's slot named this box, so taking it back here is what drops
    // it. Nothing may still name it by then: the sink is unregistered and the
    // monitor set destroyed first, exactly as they were before the box owned
    // the format.
    let mut hm: Box<hooks_monitor> = Box::from_raw(data as *mut hooks_monitor);
    events_remove_sink(hm.sink);
    if let Some((core, key)) = hm.monitor.take() {
        monitor_destroy(core, key);
    }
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
unsafe fn hooks_monitor_hook_cb(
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
            (*hm).monitor.map(|(core, _)| core),
            cmdq_running(::core::ptr::null_mut::<client>()),
            name,
            ep,
            (*hm).oo,
            1 as ::core::ffi::c_int,
        );
    }
}
unsafe fn hooks_monitor_cb(mut change: *mut monitor_change, mut data: *mut ::core::ffi::c_void) {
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
    // A change reports an absent value as the empty string, not as a missing
    // item.
    for (name, text) in [(c"value", (*change).value), (c"last", (*change).last)] {
        event_payload_set_string(ep, name.as_ptr(), |value| {
            if !text.is_null() {
                value.c_str(text);
            }
        });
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
    // `cmd_find_copy_state` carries five of the seven fields, so the rest keep
    // the zeroes the hook monitor was allocated with.
    let mut state: cmd_find_state = ::core::mem::zeroed();
    cmd_find_copy_state(&raw mut state, fs);
    let hm = Box::try_new(hooks_monitor {
        oo,
        monitor: None,
        sink: ::core::ptr::null_mut::<events_sink>(),
        fs: state,
        r#type,
        id,
        format: events_own_c_string(CStr::from_ptr(format)),
    })
    .unwrap_or_else(|_| events_out_of_memory(::core::mem::size_of::<hooks_monitor>()));

    // From here the box's address is what the monitor, the sink and the option
    // all name, so it is released to the option's slot and comes back only
    // through `hooks_monitor_free`.
    let hm: *mut hooks_monitor = Box::into_raw(hm);
    let key = monitor_create_session(
        s,
        core,
        Some(hooks_monitor_cb),
        hm as *mut ::core::ffi::c_void,
    );
    (*hm).monitor = Some((core, key));
    (*hm).sink = events_add_sink(
        name,
        Some(hooks_monitor_hook_cb),
        hm as *mut ::core::ffi::c_void,
    );
    options_set_monitor_data(o, hm as *mut ::core::ffi::c_void);
    monitor_add(core, key, name, r#type, id, format, flags);
}
pub(crate) unsafe fn hooks_monitor_to_string(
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
                (*hm).format.as_ptr(),
            );
        }
        monitor_type::MONITOR_PANE => {
            xasprintf(
                &raw mut s,
                b"%s:%%%d:%s\0".as_ptr() as *const ::core::ffi::c_char,
                name,
                (*hm).id,
                (*hm).format.as_ptr(),
            );
        }
        monitor_type::MONITOR_ALL_PANES => {
            xasprintf(
                &raw mut s,
                b"%s:%%*:%s\0".as_ptr() as *const ::core::ffi::c_char,
                name,
                (*hm).format.as_ptr(),
            );
        }
        monitor_type::MONITOR_WINDOW => {
            xasprintf(
                &raw mut s,
                b"%s:@%d:%s\0".as_ptr() as *const ::core::ffi::c_char,
                name,
                (*hm).id,
                (*hm).format.as_ptr(),
            );
        }
        monitor_type::MONITOR_ALL_WINDOWS => {
            xasprintf(
                &raw mut s,
                b"%s:@*:%s\0".as_ptr() as *const ::core::ffi::c_char,
                name,
                (*hm).format.as_ptr(),
            );
        }
        _ => {}
    }
    return s;
}
pub(crate) unsafe fn hooks_monitor_get(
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
    // Borrowed from the hook monitor, which keeps it until the option is
    // replaced or removed.
    *format = (*hm).format.as_ptr();
    return 1 as ::core::ffi::c_int;
}
pub(crate) unsafe fn hooks_monitor_get_fire_count(mut o: *mut options_entry) -> u_int {
    let mut hm: *mut hooks_monitor = options_get_monitor_data(o) as *mut hooks_monitor;
    if hm.is_null() {
        return 0 as u_int;
    }
    let Some((core, key)) = (*hm).monitor else {
        return 0 as u_int;
    };
    return monitor_get_fire_count(core, key, options_name(o));
}
pub(crate) unsafe fn hooks_monitor_get_fire_time(mut o: *mut options_entry) -> time_t {
    let mut hm: *mut hooks_monitor = options_get_monitor_data(o) as *mut hooks_monitor;
    if hm.is_null() {
        return 0 as time_t;
    }
    let Some((core, key)) = (*hm).monitor else {
        return 0 as time_t;
    };
    return monitor_get_fire_time(core, key, options_name(o));
}
#[cfg(test)]
mod tests {
    mod hooks_monitor {
        //! What a hook option owns while it monitors, and hands back when it stops.
        //!
        //! A hook's monitor set is named by a key, so replacing or removing the hook
        //! has to destroy the set the old `hooks_monitor` named exactly once: the key
        //! is taken when the set goes, and a stale one would otherwise name whatever
        //! the registry hands out next.

        use std::ffi::{CStr, CString};

        use crate::app::core::CoreState;
        use crate::config::options::{
            options_create, options_free, options_get_monitor_data, options_get_only,
        };
        use crate::runtime::deadline::{DeadlineKind, DeadlineOwner};

        use super::super::*;

        const HOOK_NAME: &CStr = c"@monitor-test";

        /// The set the hook option currently monitors through.
        unsafe fn hook_monitor(oo: *mut options) -> Option<(CoreHandle, MonitorKey)> {
            let o = options_get_only(oo, HOOK_NAME.as_ptr());
            assert!(!o.is_null(), "the hook option was created by the monitor");
            let hm = options_get_monitor_data(o).cast::<hooks_monitor>();
            assert!(!hm.is_null(), "the hook option still monitors");
            (*hm).monitor
        }

        unsafe fn add_hook_monitor_with_format(core: CoreHandle, oo: *mut options, format: &CStr) {
            let mut fs: cmd_find_state = std::mem::zeroed();
            cmd_find_clear_state(&raw mut fs, 0);
            hooks_monitor_add(
                core,
                ::core::ptr::null_mut::<cmdq_item>(),
                oo,
                HOOK_NAME.as_ptr(),
                monitor_type::MONITOR_SESSION,
                -1,
                format.as_ptr(),
                0,
                &raw mut fs,
                ::core::ptr::null_mut::<session>(),
            );
        }

        unsafe fn add_hook_monitor(core: CoreHandle, oo: *mut options) {
            add_hook_monitor_with_format(core, oo, c"#{session_name}");
        }

        #[test]
        fn replacing_and_removing_a_hook_monitor_releases_exactly_one_set_each_time() {
            let _options = crate::app::server::tests::message::global_options_guard();
            let _events = crate::events::tests::registry_turn();
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .expect("hook monitor runtime");
            let _entered = runtime.enter();
            let core = Box::new(CoreState::new());
            let handle = core.handle();
            let oo = unsafe { options_create(::core::ptr::null_mut()) };

            unsafe { add_hook_monitor(handle, oo) };
            let (_, first) = unsafe { hook_monitor(oo) }.expect("the hook monitors through a set");

            unsafe { add_hook_monitor(handle, oo) };
            let (_, second) = unsafe { hook_monitor(oo) }.expect("the replacement monitors too");

            assert_ne!(
                first, second,
                "the replacement got its own set, so the old key must not still name one",
            );
            let armed = |key| unsafe {
                handle.is_armed(
                    DeadlineOwner::Monitor(key),
                    DeadlineKind::MonitorSubscriptions,
                )
            };
            assert!(!armed(first), "the replaced set released its check");
            assert!(armed(second), "the current set is the one being checked");

            unsafe { hooks_monitor_remove(oo, HOOK_NAME.as_ptr()) };

            assert!(
                !armed(second),
                "removing the hook released the set it was monitoring through",
            );
            let o = unsafe { options_get_only(oo, HOOK_NAME.as_ptr()) };
            assert!(
                unsafe { options_get_monitor_data(o) }.is_null(),
                "the option keeps no pointer to the freed hook monitor",
            );

            unsafe { hooks_monitor_remove(oo, HOOK_NAME.as_ptr()) };

            // Freeing the options while a hook is still monitoring reaches the same
            // teardown through the option entry's own destructor.
            unsafe { add_hook_monitor(handle, oo) };
            let (_, third) = unsafe { hook_monitor(oo) }.expect("the hook monitors again");
            unsafe { options_free(oo) };
            assert!(
                !armed(third),
                "freeing the option released the set it was monitoring through",
            );
        }

        /// What the readers see of a format the hook monitor now owns itself: the same
        /// bytes and terminator a borrowed C string had, for as long as that hook is
        /// the option's, and nothing at all once it is not.
        #[test]
        fn a_hook_reports_its_own_format_until_it_is_replaced_or_removed() {
            let _options = crate::app::server::tests::message::global_options_guard();
            let _events = crate::events::tests::registry_turn();
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .expect("hook monitor format runtime");
            let _entered = runtime.enter();
            let core = Box::new(CoreState::new());
            let handle = core.handle();
            let oo = unsafe { options_create(::core::ptr::null_mut()) };

            // An embedded NUL cannot reach here: the format arrives as a C string.
            const FIRST: &CStr = c"#{session_name}";
            const SECOND: &CStr = c"#{pane_dead}";

            unsafe { add_hook_monitor_with_format(handle, oo, FIRST) };
            let o = unsafe { options_get_only(oo, HOOK_NAME.as_ptr()) };
            assert_eq!(
                unsafe { read_format(o) }.as_deref(),
                Some(FIRST),
                "the hook reports the format it was given, byte for byte",
            );
            assert_eq!(
                unsafe { read_to_string(o) }.as_deref(),
                Some(c"@monitor-test::#{session_name}"),
                "a session monitor prints as name::format",
            );

            unsafe { add_hook_monitor_with_format(handle, oo, SECOND) };
            assert_eq!(
                unsafe { read_format(o) }.as_deref(),
                Some(SECOND),
                "the replacement reports its own format, not the freed one",
            );

            unsafe { hooks_monitor_remove(oo, HOOK_NAME.as_ptr()) };
            assert_eq!(
                unsafe { read_format(o) },
                None,
                "a removed hook reports no subscription",
            );
            assert_eq!(
                unsafe { read_to_string(o) },
                None,
                "a removed hook has no value to print",
            );

            unsafe { options_free(oo) };
        }

        /// The format `hooks_monitor_get` hands back, copied out while it is still
        /// borrowed from the hook.
        unsafe fn read_format(o: *mut options_entry) -> Option<CString> {
            let mut r#type = monitor_type::MONITOR_SESSION;
            let mut id = 0;
            let mut format = ::core::ptr::null::<::core::ffi::c_char>();
            if hooks_monitor_get(o, &raw mut r#type, &raw mut id, &raw mut format) == 0 {
                return None;
            }
            assert!(
                r#type == monitor_type::MONITOR_SESSION,
                "the hook reports the type it was added with",
            );
            assert_eq!(id, -1, "the hook's id");
            Some(CStr::from_ptr(format).to_owned())
        }

        /// The printed value, which the caller owns and frees as it always did.
        unsafe fn read_to_string(o: *mut options_entry) -> Option<CString> {
            let value = hooks_monitor_to_string(o);
            if value.is_null() {
                return None;
            }
            let owned = CStr::from_ptr(value).to_owned();
            free(value as *mut ::core::ffi::c_void);
            Some(owned)
        }

        mod hooks_monitor_allocation {
            //! Exit behaviour of a hook monitor's own allocations when one is refused.
            //!
            //! A hook monitor used to be `xcalloc`ed with an `xstrdup`ed format, each of
            //! which ended the process under its own diagnostic rather than leaving a
            //! half-built subscription behind. Owning both natively keeps that policy, so
            //! there are still exactly two allocations to keep it for.
            //!
            //! That is a process-level fact, so each case re-runs this test binary as a
            //! child under the shared allocation interposer, which refuses exactly the one
            //! reservation under test.

            use std::mem::size_of;
            use std::path::Path;
            use std::process::Output;

            use crate::app::log::{log_add_level, log_open};
            use crate::platform::alloc_failure_harness::{
                arm_interposer, assert_timestamped_fatal, child_log, compile_interposer,
                new_run_root, run_child,
            };

            use super::*;

            /// Length of the format a refused copy is asked to take. It is odd and unusual
            /// so no unrelated allocation in the child matches it, and far from the size of
            /// the hook monitor itself.
            const FORMAT_SIZE: usize = 4093;

            const CHILD_ENV: &str = "SOMA_EVENTS_HOOKS_MONITOR_ALLOC_FAILURE_CHILD";
            const LOG_PREFIX: &str = "tmux-events-hooks-monitor-allocation-";
            const PROCEEDED: &str = "proceeded";

            #[derive(Clone, Copy)]
            enum Site {
                /// The hook monitor's own copy of the format, the old `xstrdup`.
                Format,
                /// The hook monitor itself, the old `xcalloc(1, sizeof *hm)`.
                Parent,
            }

            const SITES: [Site; 2] = [Site::Format, Site::Parent];

            impl Site {
                fn case(self) -> &'static str {
                    match self {
                        Self::Format => "format",
                        Self::Parent => "parent",
                    }
                }

                fn child_test(self) -> &'static str {
                    match self {
                        Self::Format => concat!(
                            "events::hooks::tests::hooks_monitor::hooks_monitor_allocation::",
                            "format_child"
                        ),
                        Self::Parent => concat!(
                            "events::hooks::tests::hooks_monitor::hooks_monitor_allocation::",
                            "parent_child"
                        ),
                    }
                }

                /// Byte count the interposer refuses. Both sites reserve exactly what they
                /// need, so this is also the size the diagnostic accounts for.
                fn fail_size(self) -> usize {
                    match self {
                        Self::Format => FORMAT_SIZE + 1,
                        Self::Parent => size_of::<hooks_monitor>(),
                    }
                }

                /// Text the refused reservation is fatal under, kept from the allocator C
                /// used at that step.
                fn expected_fatal(self) -> String {
                    match self {
                        Self::Format => "fatal: Cannot allocate memory: xstrdup".to_owned(),
                        Self::Parent => format!(
                            "fatal: Cannot allocate memory: xcalloc: allocating {} bytes",
                            size_of::<hooks_monitor>()
                        ),
                    }
                }
            }

            #[test]
            fn hook_monitor_format_allocation_failure_exits_like_fatal() {
                prove_fatal(Site::Format);
            }

            #[test]
            fn hook_monitor_allocation_failure_exits_like_fatal() {
                prove_fatal(Site::Parent);
            }

            /// Negative control: the same children adding the same hook monitor with only
            /// the interposer removed. Each path then finishes and records it, so the fatal
            /// exits above are attributable to the injected failure rather than to the hook
            /// monitor or the child harness.
            #[test]
            fn hook_monitor_allocation_paths_proceed_without_the_injected_failure() {
                for site in SITES {
                    let run_root =
                        new_run_root(&format!("events-hooks-monitor-control-{}", site.case()));

                    let output = spawn(&run_root, site, None);
                    let log = child_log(&run_root, LOG_PREFIX);

                    assert_eq!(
                        output.status.code(),
                        Some(0),
                        "{} control child did not finish normally: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                        site.case(),
                        output.status,
                        String::from_utf8_lossy(&output.stdout),
                        String::from_utf8_lossy(&output.stderr),
                    );
                    assert!(
                        !log.contains("fatal:"),
                        "{} control child reported a fatal without an injected failure:\n{log}",
                        site.case(),
                    );
                    assert!(
                        run_root.join(PROCEEDED).is_file(),
                        "{} control child never reached the end of the production path",
                        site.case(),
                    );

                    std::fs::remove_dir_all(&run_root)
                        .expect("failed to clean the hook monitor control directory");
                }
            }

            fn prove_fatal(site: Site) {
                let run_root = new_run_root(&format!("events-hooks-monitor-{}", site.case()));
                let preload = compile_interposer(&run_root);

                let output = spawn(&run_root, site, Some(&preload));
                let log = child_log(&run_root, LOG_PREFIX);

                assert_eq!(
                    output.status.code(),
                    Some(1),
                    "{} refused allocation did not exit like fatal: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                    site.case(),
                    output.status,
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr),
                );
                let stderr = String::from_utf8_lossy(&output.stderr);
                assert!(
                    !stderr.contains("memory allocation of"),
                    "{} aborted in the allocator instead of exiting like fatal:\n{stderr}",
                    site.case(),
                );
                assert_timestamped_fatal(&log, &site.expected_fatal());
                assert!(
                    !run_root.join(PROCEEDED).exists(),
                    "{} recorded progress after a refused allocation",
                    site.case(),
                );

                std::fs::remove_dir_all(&run_root)
                    .expect("failed to clean the hook monitor failure directory");
            }

            fn spawn(run_root: &Path, site: Site, preload: Option<&Path>) -> Output {
                run_child(
                    run_root,
                    CHILD_ENV,
                    site.child_test(),
                    site.fail_size(),
                    preload,
                )
            }

            /// Adds one hook monitor in the child with the interposer already armed.
            ///
            /// The option entry and every other allocation the first add needs are made
            /// before arming, and the long format is built with spare capacity, so the only
            /// reservations the armed add still makes are the format copy and the hook
            /// monitor itself.
            fn run_armed_add() {
                if std::env::var_os(CHILD_ENV).is_none() {
                    return;
                }
                let _options = crate::app::server::tests::message::global_options_guard();
                let _events = crate::events::tests::registry_turn();
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_time()
                    .build()
                    .expect("hook monitor allocation runtime");
                let _entered = runtime.enter();
                let core = Box::new(CoreState::new());
                let handle = core.handle();

                let mut format = Vec::with_capacity(2 * FORMAT_SIZE);
                format.resize(FORMAT_SIZE, b'f');
                let format = CString::new(format).expect("the long format has no NUL");

                unsafe {
                    log_add_level();
                    log_open(c"events-hooks-monitor-allocation".as_ptr());
                    let oo = options_create(::core::ptr::null_mut());
                    add_hook_monitor_with_format(handle, oo, format.as_c_str());
                    hooks_monitor_remove(oo, HOOK_NAME.as_ptr());

                    arm_interposer();
                    add_hook_monitor_with_format(handle, oo, format.as_c_str());

                    std::fs::write(PROCEEDED, b"1")
                        .expect("failed to record hook monitor progress");
                    hooks_monitor_remove(oo, HOOK_NAME.as_ptr());
                    options_free(oo);
                }
            }

            /// The two children run the same path; which reservation is refused is the
            /// size the parent armed the interposer with.
            #[test]
            fn format_child() {
                run_armed_add();
            }

            #[test]
            fn parent_child() {
                run_armed_add();
            }
        }
    }
}
