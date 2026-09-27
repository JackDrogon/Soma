use crate::app::core::CoreHandle;
pub use crate::app::server_client::client;
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_find::{
    FindFlags, cmd_find_clear_state, cmd_find_copy_state, cmd_find_empty_state, cmd_find_from_nothing,
    cmd_find_from_pane, cmd_find_from_session, cmd_find_from_winlink, cmd_find_from_winlink_pane,
    cmd_find_valid_state,
};
use crate::command::cmd_parse::{ParseError, cmd_parse_from_string};
use crate::command::cmd_queue::{
    QueueStateFlags, cmdq_add_formats, cmdq_append, cmdq_error_fmt, cmdq_free_state, cmdq_get_client,
    cmdq_get_command, cmdq_get_event, cmdq_get_flags, cmdq_get_target, cmdq_insert_after, cmdq_new_state,
    cmdq_running,
};
use crate::events::payload::{event_payload_create, event_payload_get_target, event_payload_set_target};
use crate::events::{
    events_add_hook_event, events_add_sink, events_fire, events_is_hook_event, events_out_of_memory,
    events_own_c_bytes, events_remove_sink,
};
use crate::format::{format_create_defaults, format_create_no_jobs, format_free, format_log_debug};
use crate::platform::bytes::build_c_string_or_fatal;
use crate::platform::libc_bindings::{free, memset};
use std::ffi::CString;
use std::ptr;

pub use crate::command::arguments::cmd_list;
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::format::format_tree;
pub use crate::mux::session::session;

use crate::config::options::{
    OptionEntry, OptionStore, options_array_first, options_array_next, options_get_monitor_data,
    options_hook_fired, options_search, options_set_monitor_data,
};
use crate::config::options_table::{OPTIONS_TABLE, OptionFlags};

pub use crate::events::events_sink;
use crate::events::monitor::{
    monitor_add, monitor_create_session, monitor_destroy, monitor_get_fire_count, monitor_get_fire_time,
};
pub use crate::events::monitor::{monitor_change, monitor_type};
pub use crate::events::payload::event_payload;
use crate::mux::model::MonitorKey;

pub use crate::command::cmd_queue::cmdq_state;

use crate::app::log::{log_debug, log_get_level};
use crate::app::tmux::global_s_options;
use crate::command::cmd::{CmdList, cmd_list_print};
use crate::platform::xmalloc::xasprintf;

macro_rules! event_c_bytes {
    ($value:expr) => {
        std::ffi::CStr::from_ptr($value).to_bytes()
    };
}
pub(super) use event_c_bytes;

#[derive(Copy, Clone)]
#[repr(C)]
pub struct hooks_data {
    pub name: *const ::core::ffi::c_char,
    pub fs: cmd_find_state,
    pub formats: *mut format_tree,
    pub oo: *mut OptionStore,
    pub client: *mut client,
    pub expand: i32,
}
/// What a hook option owns while it monitors.
///
/// The option holds one of these through its untyped `monitor_data` slot, so
/// [`hooks_monitor_add`] leaks the box into that slot and
/// [`hooks_monitor_free`] is the sole place it is taken back and dropped. The
/// address handed to the monitor and sink callbacks is that box's, which is why
/// it must not move for as long as the option keeps it.
struct hooks_monitor {
    oo: *mut OptionStore,
    /// The monitor set this hook subscribes through, named by the role that
    /// owns it. Set once the monitor exists and taken when it is destroyed, so
    /// no teardown path can destroy it twice.
    monitor: Option<(CoreHandle, MonitorKey)>,
    sink: *mut events_sink,
    fs: cmd_find_state,
    r#type: monitor_type,
    id: i32,
    /// The format this hook monitors. Callers read it as a borrowed C string
    /// through [`hooks_monitor_get`], which stays good until the hook is
    /// replaced or removed.
    format: CString,
}
pub use crate::platform::libc_bindings::NULL;
pub const FORMAT_NOJOBS: i32 = 0x4 as i32;
pub const FORMAT_NONE: i32 = 0;
unsafe fn hooks_insert_one(
    mut item: *mut cmdq_item,
    mut hd: *mut hooks_data,
    mut cmdlist: *mut cmd_list,
    mut state: *mut cmdq_state,
) -> *mut cmdq_item {
    if cmdlist.is_null() {
        return item;
    }
    if log_get_level() != 0 {
        let s = cmd_list_print(cmdlist, 0 as i32);
        log_debug(
            b"%s: hook %s is: %s\0".as_ptr() as *const ::core::ffi::c_char,
            b"hooks_insert_one\0".as_ptr() as *const ::core::ffi::c_char,
            (*hd).name,
            s,
        );
        free(s as *mut ::core::ffi::c_void);
    }
    let new_item = cmdq_get_command(cmdlist, state);
    if !item.is_null() {
        return cmdq_insert_after(item, new_item);
    }
    return cmdq_append(ptr::null_mut(), new_item);
}
unsafe fn hooks_parse(
    core: Option<CoreHandle>,
    mut hd: *mut hooks_data,
    target: &cmd_find_state,
    value: &[u8],
) -> Result<std::rc::Rc<CmdList>, ParseError> {
    if (*hd).expand == 0 {
        return cmd_parse_from_string(build_c_string_or_fatal(|out| out.bytes(value)).as_ptr(), ptr::null_mut());
    }
    let ft = format_create_defaults(
        core.expect("expanded hook missing core handle"),
        ptr::null_mut(),
        (*hd).client,
        target.session(),
        target.winlink(),
        target.pane(),
    );
    // SAFETY: this newly created tree is exclusively owned until `format_free` below.
    let tree = &mut *ft;
    if !(*hd)
        .formats
        .is_null()
    {
        tree.merge(&*(*hd).formats);
    }
    let expanded = tree.expand(value);
    format_free(ft);
    cmd_parse_from_string(build_c_string_or_fatal(|out| out.bytes(&expanded)).as_ptr(), ptr::null_mut())
}
unsafe fn hooks_insert(core: Option<CoreHandle>, mut item: *mut cmdq_item, mut hd: *mut hooks_data) {
    let mut target = cmd_find_state::default();
    let mut oo: *mut OptionStore = ptr::null_mut();
    let mut o: *mut OptionEntry = ptr::null_mut();
    log_debug(
        b"%s: inserting hook %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"hooks_insert\0".as_ptr() as *const ::core::ffi::c_char,
        (*hd).name,
    );
    let name = event_c_bytes!((*hd).name);
    cmd_find_clear_state(&mut target, FindFlags::empty());
    // SAFETY: the hook data owns its state; nothing else reaches it here.
    let hook_target = &(*hd).fs;
    if cmd_find_empty_state(hook_target) != 0 || cmd_find_valid_state(hook_target) == 0 {
        cmd_find_from_nothing(&mut target, FindFlags::empty());
    } else {
        cmd_find_copy_state(&mut target, hook_target);
    }
    if !(*hd)
        .oo
        .is_null()
    {
        oo = (*hd).oo;
        // SAFETY: this branch exclusively uses the selected option store for the lookup.
        let options = &mut *oo;
        o = options.get_only(name);
    } else {
        let session = target.session();
        if session.is_null() {
            oo = global_s_options;
        } else {
            oo = (*session).options;
        }
        // SAFETY: the selected option store stays live for the lookup.
        let options = &mut *oo;
        o = options.get(name);
        let pane = target.pane();
        if o.is_null() && !pane.is_null() {
            oo = (*pane).options;
            // SAFETY: the pane's option store stays live for the lookup.
            let options = &mut *oo;
            o = options.get(name);
        }
        let winlink = target.winlink();
        if o.is_null() && !winlink.is_null() {
            let winlink = &*winlink;
            let window = &*winlink.window();
            oo = window.options;
            // SAFETY: the window's option store stays live for the lookup.
            let options = &mut *oo;
            o = options.get(name);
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
    let state = if item.is_null() {
        cmdq_new_state(&mut target, ptr::null_mut(), QueueStateFlags::NO_HOOKS)
    } else {
        cmdq_new_state(&mut target, cmdq_get_event(item), QueueStateFlags::NO_HOOKS)
    };
    cmdq_add_formats(state, (*hd).formats);
    if *(*hd).name as i32 == '@' as i32 {
        // SAFETY: the selected option store stays live for this owned read.
        let options = &mut *oo;
        let value = options.string(name);
        match hooks_parse(core, hd, &target, &value) {
            Err(error) => {
                log_debug(
                    b"%s: can't parse hook %s: %s\0".as_ptr() as *const ::core::ffi::c_char,
                    b"hooks_insert\0".as_ptr() as *const ::core::ffi::c_char,
                    (*hd).name,
                    error
                        .message()
                        .as_ptr(),
                );
            }
            Ok(list) => {
                hooks_insert_one(item, hd, std::rc::Rc::as_ptr(&list).cast_mut(), state);
            }
        }
    } else {
        let mut a = options_array_first(o);
        while !a.is_null() {
            if (*hd).expand != 0 {
                // SAFETY: array iteration keeps this item live until the cursor advances.
                let option_item = &*a;
                let value = option_item.string();
                match hooks_parse(core, hd, &target, &value) {
                    Err(error) => {
                        cmdq_error_fmt(item, |message| {
                            message.bytes(
                                error
                                    .message()
                                    .to_bytes(),
                            )
                        });
                    }
                    Ok(list) => item = hooks_insert_one(item, hd, std::rc::Rc::as_ptr(&list).cast_mut(), state),
                }
            } else {
                // SAFETY: array iteration keeps this item live until the cursor advances.
                let option_item = &*a;
                let cmdlist = option_item.command();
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
    mut oo: *mut OptionStore,
    mut expand: i32,
) {
    let mut hd: hooks_data = hooks_data {
        name: ptr::null(),
        fs: cmd_find_state::default(),
        formats: ptr::null_mut(),
        oo: ptr::null_mut(),
        client: ptr::null_mut(),
        expand: 0,
    };
    if !item.is_null() && cmdq_get_flags(item).contains(QueueStateFlags::NO_HOOKS) {
        return;
    }
    // SAFETY: the event keeps the payload live for this insertion.
    let payload = &mut *ep;
    let c = payload
        .client(b"client")
        .unwrap_or(ptr::null_mut());
    let ft = format_create_no_jobs(c, item, FORMAT_NONE, FORMAT_NOJOBS);
    payload.add_formats(ft, b"hook_");
    // SAFETY: this newly created tree is exclusively owned until `format_free` below.
    let tree = &mut *ft;
    tree.add(b"hook", |message| message.bytes(event_c_bytes!(name)));
    format_log_debug(ft, b"hooks_insert_event\0".as_ptr() as *const ::core::ffi::c_char);
    memset(&raw mut hd as *mut ::core::ffi::c_void, 0 as ::core::ffi::c_int, size_of::<hooks_data>());
    hd.name = name;
    cmd_find_clear_state(&mut hd.fs, FindFlags::empty());
    event_payload_get_target(ep, &mut hd.fs);
    hd.formats = ft;
    hd.oo = oo;
    hd.client = c;
    hd.expand = expand;
    hooks_insert(core, item, &raw mut hd);
    format_free(ft);
}
unsafe fn hooks_event_cb(mut name: *const ::core::ffi::c_char, mut ep: *mut event_payload) {
    // SAFETY: the event keeps the payload live for this callback.
    let payload = &*ep;
    if payload
        .pointer::<hooks_monitor>(b"_hooks_monitor")
        .is_some()
    {
        return;
    }
    let mut item = payload
        .pointer::<cmdq_item>(b"_cmdq_item")
        .unwrap_or(ptr::null_mut());
    if !item.is_null() {
        hooks_insert_event(None, item, name, ep, ptr::null_mut(), 0 as i32);
        return;
    }
    item = cmdq_running(ptr::null_mut());
    if item.is_null() || !cmdq_get_flags(item).contains(QueueStateFlags::NO_HOOKS) {
        hooks_insert_event(None, ptr::null_mut(), name, ep, ptr::null_mut(), 0 as i32);
    }
}
/// Makes `name` a hook event, so firing it inserts whatever commands the
/// matching option holds.
///
/// tmux recorded the name in a list of its own beside the sink it registered.
/// The sink is that record now, so this keeps the list's one rule: a name
/// already known stays as it is, with nothing added a second time.
pub(crate) unsafe fn hooks_add_event(name: *const ::core::ffi::c_char) {
    events_add_hook_event(name, |name, ep| hooks_event_cb(name, ep));
}
pub(crate) unsafe fn hooks_is_event(name: *const ::core::ffi::c_char) -> i32 {
    events_is_hook_event(name) as i32
}
pub unsafe fn hooks_valid_event_name(mut name: *const ::core::ffi::c_char) -> i32 {
    if *name as i32 == '@' as i32 {
        return 1 as i32;
    }
    let oe = options_search(name);
    return (!oe.is_null()
        && (*oe)
            .flags
            .contains(OptionFlags::HOOK)) as i32;
}
pub(crate) unsafe fn hooks_build_events() {
    for oe in OPTIONS_TABLE {
        if oe
            .flags
            .contains(OptionFlags::HOOK)
        {
            hooks_add_event(
                oe.name
                    .as_ptr(),
            );
        }
    }
}
pub(crate) unsafe fn hooks_run(
    core: CoreHandle,
    mut item: *mut cmdq_item,
    mut name: *const ::core::ffi::c_char,
) {
    let target = cmdq_get_target(item);
    let mut hd: hooks_data = hooks_data {
        name: ptr::null(),
        fs: cmd_find_state::default(),
        formats: ptr::null_mut(),
        oo: ptr::null_mut(),
        client: ptr::null_mut(),
        expand: 0,
    };
    hd.name = name;
    cmd_find_copy_state(&mut hd.fs, target);
    hd.client = cmdq_get_client(item);
    hd.formats = format_create_no_jobs(ptr::null_mut(), ptr::null_mut(), 0 as i32, FORMAT_NOJOBS);
    // SAFETY: the hook owns this tree until `format_free` below.
    let tree = &mut *hd.formats;
    tree.add(b"hook", |message| message.bytes(event_c_bytes!(name)));
    format_log_debug(hd.formats, b"hooks_run\0".as_ptr() as *const ::core::ffi::c_char);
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
    if let Some((core, key)) = hm
        .monitor
        .take()
    {
        monitor_destroy(core, key);
    }
}
pub(crate) unsafe fn hooks_monitor_remove(mut oo: *mut OptionStore, mut name: *const ::core::ffi::c_char) {
    // SAFETY: the caller keeps this option store live for removal.
    let options = &mut *oo;
    let o = options.get_only(event_c_bytes!(name));
    if o.is_null() {
        return;
    }
    let hm = options_get_monitor_data(o) as *mut hooks_monitor;
    if !hm.is_null() {
        options_set_monitor_data(o, NULL);
        hooks_monitor_free(hm as *mut ::core::ffi::c_void);
    }
}
unsafe fn hooks_monitor_hook_cb(
    mut name: *const ::core::ffi::c_char,
    mut ep: *mut event_payload,
    hm: *mut hooks_monitor,
) {
    // SAFETY: the event keeps the payload live for this callback.
    let payload = &*ep;
    if payload.pointer::<hooks_monitor>(b"_hooks_monitor") == Some(hm) {
        hooks_insert_event(
            (*hm)
                .monitor
                .map(|(core, _)| core),
            cmdq_running(ptr::null_mut()),
            name,
            ep,
            (*hm).oo,
            1 as i32,
        );
    }
}
unsafe fn hooks_monitor_cb(change_pointer: *mut monitor_change, hm: *mut hooks_monitor) {
    // SAFETY: monitor callbacks receive this stack value only for the duration of the call.
    let change = &*change_pointer;
    let session_pointer = change.session();
    let winlink_pointer = change.winlink();
    let pane_pointer = change.pane();
    let mut target = cmd_find_state::default();
    let ep = event_payload_create();
    let payload = &mut *ep;
    payload.set_pointer(b"_hooks_monitor", hm, None);
    cmd_find_clear_state(&mut target, FindFlags::empty());
    if let (Some(winlink), Some(pane)) = (winlink_pointer.as_ref(), pane_pointer.as_ref())
        && pane.window() == winlink.window()
    {
        cmd_find_from_winlink_pane(&mut target, winlink_pointer, pane_pointer, FindFlags::empty());
    } else if !winlink_pointer.is_null() {
        cmd_find_from_winlink(&mut target, winlink_pointer, FindFlags::empty());
    } else if !pane_pointer.is_null() {
        cmd_find_from_pane(&mut target, pane_pointer, FindFlags::empty());
    } else if !session_pointer.is_null() {
        cmd_find_from_session(&mut target, session_pointer, FindFlags::empty());
    } else {
        cmd_find_copy_state(&mut target, &(*hm).fs);
    }
    event_payload_set_target(ep, &target);
    // A change reports an absent value as the empty string, not as a missing
    // item.
    payload.set(b"value", change.value());
    match change.last() {
        Some(last) => payload.set(b"last", last),
        None => payload.set(b"last", b""),
    }
    if !change
        .client
        .is_null()
    {
        payload.set_client(b"client", &mut *change.client);
    }
    if !session_pointer.is_null() {
        payload.set_session(b"session", &*session_pointer);
    }
    // The payload retains sessions, windows and panes; the winlink itself is only read.
    if let Some(winlink) = winlink_pointer.as_ref() {
        if session_pointer.is_null() {
            payload.set_session(b"session", &*winlink.session());
        }
        payload.set_window(b"window", &*winlink.window());
        payload.set_int(b"window_index", winlink.idx);
    }
    if !pane_pointer.is_null() {
        payload.set_pane(b"pane", &mut *pane_pointer);
        if winlink_pointer.is_null() {
            let pane = &*pane_pointer;
            payload.set_window(b"window", &*pane.window());
        }
    }
    events_fire(change.name, ep);
}
pub(crate) unsafe fn hooks_monitor_add(
    core: CoreHandle,
    _item: *mut cmdq_item,
    mut oo: *mut OptionStore,
    mut name: *const ::core::ffi::c_char,
    mut r#type: monitor_type,
    mut id: i32,
    mut format: *const ::core::ffi::c_char,
    mut flags: i32,
    target: &cmd_find_state,
    mut s: *mut session,
) {
    hooks_monitor_remove(oo, name);
    let name_bytes = event_c_bytes!(name);
    // SAFETY: the caller keeps this option store live for the update.
    let options = &mut *oo;
    let mut o = options.get_only(name_bytes);
    if o.is_null() {
        o = options.set_string(name_bytes, b"", false);
    }
    // `cmd_find_copy_state` leaves the flags and current state alone, so
    // they keep the zeroes the hook monitor was allocated with.
    let mut state = cmd_find_state::default();
    cmd_find_copy_state(&mut state, target);
    let hm = Box::try_new(hooks_monitor {
        oo,
        monitor: None,
        sink: ptr::null_mut(),
        fs: state,
        r#type,
        id,
        format: events_own_c_bytes(event_c_bytes!(format)),
    })
    .unwrap_or_else(|_| events_out_of_memory(size_of::<hooks_monitor>()));

    // From here the box's address is what the monitor, the sink and the option
    // all name, so it is released to the option's slot and comes back only
    // through `hooks_monitor_free`.
    let hm: *mut hooks_monitor = Box::into_raw(hm);
    let key = monitor_create_session(s, core, move |change| hooks_monitor_cb(change, hm));
    (*hm).monitor = Some((core, key));
    (*hm).sink = events_add_sink(name, move |name, ep| hooks_monitor_hook_cb(name, ep, hm));
    options_set_monitor_data(o, hm as *mut ::core::ffi::c_void);
    monitor_add(core, key, name, r#type, id, format, flags);
}
pub(crate) unsafe fn hooks_monitor_to_string(mut o: *mut OptionEntry) -> *mut ::core::ffi::c_char {
    let hm = options_get_monitor_data(o) as *mut hooks_monitor;
    let mut s: *mut ::core::ffi::c_char = ptr::null_mut();
    if hm.is_null() {
        return ptr::null_mut();
    }
    // SAFETY: the option entry owns its name for this formatting call.
    let option = &*o;
    let name = option.name();
    let separator = match (*hm).r#type {
        monitor_type::MONITOR_SESSION => b"::".to_vec(),
        monitor_type::MONITOR_PANE => format!(":%{}:", (*hm).id).into_bytes(),
        monitor_type::MONITOR_ALL_PANES => b":%*:".to_vec(),
        monitor_type::MONITOR_WINDOW => format!(":@{}:", (*hm).id).into_bytes(),
        monitor_type::MONITOR_ALL_WINDOWS => b":@*:".to_vec(),
        _ => return ptr::null_mut(),
    };
    xasprintf(
        &raw mut s,
        c"%s".as_ptr(),
        build_c_string_or_fatal(|out| {
            out.bytes(&name);
            out.bytes(&separator);
            out.bytes(
                (*hm)
                    .format
                    .as_bytes(),
            );
        })
        .as_ptr(),
    );
    s
}
pub(crate) unsafe fn hooks_monitor_get(
    mut o: *mut OptionEntry,
    mut r#type: *mut monitor_type,
    mut id: *mut i32,
    mut format: *mut *const ::core::ffi::c_char,
) -> i32 {
    let mut hm: *mut hooks_monitor = options_get_monitor_data(o) as *mut hooks_monitor;
    if hm.is_null() {
        return 0 as i32;
    }
    *r#type = (*hm).r#type;
    *id = (*hm).id;
    // Borrowed from the hook monitor, which keeps it until the option is
    // replaced or removed.
    *format = (*hm)
        .format
        .as_ptr();
    return 1 as i32;
}
pub(crate) unsafe fn hooks_monitor_get_fire_count(mut o: *mut OptionEntry) -> u32 {
    let hm = options_get_monitor_data(o) as *mut hooks_monitor;
    if hm.is_null() {
        return 0 as u32;
    }
    let Some((core, key)) = (*hm).monitor else {
        return 0 as u32;
    };
    // SAFETY: the option entry owns its name for this lookup.
    let option = &*o;
    let name = option.name();
    return monitor_get_fire_count(core, key, build_c_string_or_fatal(|out| out.bytes(&name)).as_ptr());
}
pub(crate) unsafe fn hooks_monitor_get_fire_time(mut o: *mut OptionEntry) -> i64 {
    let hm = options_get_monitor_data(o) as *mut hooks_monitor;
    if hm.is_null() {
        return 0 as i64;
    }
    let Some((core, key)) = (*hm).monitor else {
        return 0 as i64;
    };
    // SAFETY: the option entry owns its name for this lookup.
    let option = &*o;
    let name = option.name();
    return monitor_get_fire_time(core, key, build_c_string_or_fatal(|out| out.bytes(&name)).as_ptr());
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
        use crate::config::options::{options_create, options_free, options_get_monitor_data};
        use crate::runtime::deadline::{DeadlineKind, DeadlineOwner};

        use super::super::*;

        const HOOK_NAME: &CStr = c"@monitor-test";

        unsafe fn hook_option(options: *mut OptionStore) -> *mut OptionEntry {
            // SAFETY: the fixture keeps its option store live for every lookup.
            (&mut *options).get_only(HOOK_NAME.to_bytes())
        }

        /// The set the hook option currently monitors through.
        unsafe fn hook_monitor(oo: *mut OptionStore) -> Option<(CoreHandle, MonitorKey)> {
            let o = hook_option(oo);
            assert!(!o.is_null(), "the hook option was created by the monitor");
            let hm = options_get_monitor_data(o).cast::<hooks_monitor>();
            assert!(!hm.is_null(), "the hook option still monitors");
            (*hm).monitor
        }

        unsafe fn add_hook_monitor_with_format(core: CoreHandle, oo: *mut OptionStore, format: &CStr) {
            let mut target = cmd_find_state::default();
            cmd_find_clear_state(&mut target, FindFlags::empty());
            hooks_monitor_add(
                core,
                ptr::null_mut(),
                oo,
                HOOK_NAME.as_ptr(),
                monitor_type::MONITOR_SESSION,
                -1,
                format.as_ptr(),
                0,
                &target,
                ptr::null_mut(),
            );
        }

        unsafe fn add_hook_monitor(core: CoreHandle, oo: *mut OptionStore) {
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
            let options = options_create(None);

            unsafe { add_hook_monitor(handle, options) };
            let (_, first) = unsafe { hook_monitor(options) }.expect("the hook monitors through a set");

            unsafe { add_hook_monitor(handle, options) };
            let (_, second) = unsafe { hook_monitor(options) }.expect("the replacement monitors too");

            assert_ne!(first, second, "the replacement got its own set, so the old key must not still name one",);
            let armed = |key| unsafe {
                handle.is_armed(DeadlineOwner::Monitor(key), DeadlineKind::MonitorSubscriptions)
            };
            assert!(!armed(first), "the replaced set released its check");
            assert!(armed(second), "the current set is the one being checked");

            unsafe { hooks_monitor_remove(options, HOOK_NAME.as_ptr()) };

            assert!(!armed(second), "removing the hook released the set it was monitoring through",);
            let o = unsafe { hook_option(options) };
            assert!(
                unsafe { options_get_monitor_data(o) }.is_null(),
                "the option keeps no pointer to the freed hook monitor",
            );

            unsafe { hooks_monitor_remove(options, HOOK_NAME.as_ptr()) };

            // Freeing the options while a hook is still monitoring reaches the same
            // teardown through the option entry's own destructor.
            unsafe { add_hook_monitor(handle, options) };
            let (_, third) = unsafe { hook_monitor(options) }.expect("the hook monitors again");
            unsafe { options_free(options) };
            assert!(!armed(third), "freeing the option released the set it was monitoring through",);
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
            let options = options_create(None);

            // An embedded NUL cannot reach here: the format arrives as a C string.
            const FIRST: &CStr = c"#{session_name}";
            const SECOND: &CStr = c"#{pane_dead}";

            unsafe { add_hook_monitor_with_format(handle, options, FIRST) };
            let o = unsafe { hook_option(options) };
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

            unsafe { add_hook_monitor_with_format(handle, options, SECOND) };
            assert_eq!(
                unsafe { read_format(o) }.as_deref(),
                Some(SECOND),
                "the replacement reports its own format, not the freed one",
            );

            unsafe { hooks_monitor_remove(options, HOOK_NAME.as_ptr()) };
            assert_eq!(unsafe { read_format(o) }, None, "a removed hook reports no subscription",);
            assert_eq!(unsafe { read_to_string(o) }, None, "a removed hook has no value to print",);

            unsafe { options_free(options) };
        }

        /// The format `hooks_monitor_get` hands back, copied out while it is still
        /// borrowed from the hook.
        unsafe fn read_format(o: *mut OptionEntry) -> Option<CString> {
            let mut r#type = monitor_type::MONITOR_SESSION;
            let mut id = 0;
            let mut format = ptr::null();
            if hooks_monitor_get(o, &raw mut r#type, &raw mut id, &raw mut format) == 0 {
                return None;
            }
            assert!(r#type == monitor_type::MONITOR_SESSION, "the hook reports the type it was added with",);
            assert_eq!(id, -1, "the hook's id");
            Some(CStr::from_ptr(format).to_owned())
        }

        /// The printed value, which the caller owns and frees as it always did.
        unsafe fn read_to_string(o: *mut OptionEntry) -> Option<CString> {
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
                arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root, run_child,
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
                    let run_root = new_run_root(&format!("events-hooks-monitor-control-{}", site.case()));

                    let output = spawn(&run_root, site, None);
                    let log = child_log(&run_root, LOG_PREFIX);

                    assert_eq!(
                        output
                            .status
                            .code(),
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
                        run_root
                            .join(PROCEEDED)
                            .is_file(),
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
                    output
                        .status
                        .code(),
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
                    !run_root
                        .join(PROCEEDED)
                        .exists(),
                    "{} recorded progress after a refused allocation",
                    site.case(),
                );

                std::fs::remove_dir_all(&run_root).expect("failed to clean the hook monitor failure directory");
            }

            fn spawn(run_root: &Path, site: Site, preload: Option<&Path>) -> Output {
                run_child(run_root, CHILD_ENV, site.child_test(), site.fail_size(), preload)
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
                    let options = options_create(None);
                    add_hook_monitor_with_format(handle, options, format.as_c_str());
                    hooks_monitor_remove(options, HOOK_NAME.as_ptr());

                    arm_interposer();
                    add_hook_monitor_with_format(handle, options, format.as_c_str());

                    std::fs::write(PROCEEDED, b"1").expect("failed to record hook monitor progress");
                    hooks_monitor_remove(options, HOOK_NAME.as_ptr());
                    options_free(options);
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
