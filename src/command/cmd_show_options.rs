use crate::app::core::CoreHandle;
use crate::platform::libc_bindings::free;
use std::ptr;

use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command, cmd};
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::events::monitor::monitor_type;
use crate::format::{format_create_from_target, format_free, format_single_from_target_bytes};
use bstr::BString;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

use crate::command::cmd::CmdEntryFlags;
use crate::command::cmd::{cmd_get_args, cmd_get_entry};
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_target, cmdq_print_data};
use crate::config::options::{
    OptionArrayItem, OptionEntry, OptionMatchError, OptionStore, options_array_first, options_array_next,
    options_first, options_get_fire_count, options_get_fire_time, options_get_monitor_data, options_is_array,
    options_is_string, options_match_name, options_next, options_scope_from_flags, options_scope_from_name,
    options_table_entry, options_to_string,
};
use crate::config::options_table::{OPTIONS_TABLE, OptionDef, OptionFlags, OptionScope};
use crate::events::hooks::{
    hooks_is_event, hooks_monitor_get, hooks_monitor_get_fire_count, hooks_monitor_get_fire_time,
    hooks_monitor_to_string,
};

use crate::platform::bytes::build_c_string_or_fatal;
use std::ffi::{CStr, CString};
pub const SHOW_OPTIONS_TEMPLATE: &CStr = c"#{?option_value_only,#{option_value},#{option_name}#{?option_has_array_key,[#{option_array_key}],}#{?option_is_parent,*,}#{?option_has_value, #{?option_is_string,#{q/a:option_value},#{option_value}},}}";
pub const SHOW_HOOKS_MONITOR_TEMPLATE: &CStr = c"#{option_name}:#{hook_monitor_target}:#{hook_monitor_format}";
pub static cmd_show_options_entry: cmd_entry = cmd_entry {
    name: c"show-options",
    alias: Some(c"show"),
    args: args_parse {
        template: c"AgF:Hpqst:vw",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-AgHpqsvw] [-F format] [-t target-pane] [option]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_show_options_exec,
};
pub static cmd_show_window_options_entry: cmd_entry = cmd_entry {
    name: c"show-window-options",
    alias: Some(c"showw"),
    args: args_parse {
        template: c"F:gvt:",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-gv] [-F format] [-t target-window] [option]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_show_options_exec,
};
pub static cmd_show_hooks_entry: cmd_entry = cmd_entry {
    name: c"show-hooks",
    alias: None,
    args: args_parse {
        template: c"BF:gpt:w",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-Bgpw] [-F format] [-t target-pane] [hook]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_show_options_exec,
};
unsafe fn cmd_show_options_exec(
    command: &Command,
    item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let self_0 = (command as *const Command).cast_mut();
    let arguments_pointer = cmd_get_args(self_0);
    // SAFETY: the command owns its arguments for the duration of this synchronous handler.
    let arguments = &*arguments_pointer;
    let target = cmdq_get_target(item);
    let mut window: i32 = 0;
    let mut parent: i32 = 0;
    let mut print_parent: i32 = 0;
    let mut o: *mut OptionEntry = ptr::null_mut();
    window = (cmd_get_entry(self_0) == &raw const cmd_show_window_options_entry) as i32;
    if arguments.count() == 0 {
        let (scope, oo) = match options_scope_from_flags(arguments_pointer, window != 0, target) {
            Ok(found) => found,
            Err(error) => {
                if arguments.flag_count(b'q') != 0 {
                    return Ok(CmdFlow::Normal);
                }
                cmdq_error_fmt(item, |message| {
                    message.bytes(
                        error
                            .message()
                            .to_bytes(),
                    )
                });
                return Err(CmdError);
            }
        };
        if cmd_get_entry(self_0) == &raw const cmd_show_hooks_entry && arguments.flag_count(b'B') != 0 {
            o = options_first(oo);
            while !o.is_null() {
                cmd_show_hooks_print_monitor(io.core_handle(), self_0, item, o);
                o = options_next(o);
            }
            return Ok(CmdFlow::Normal);
        }
        return cmd_show_options_all(io.core_handle(), self_0, item, scope, oo);
    }
    let argument = format_single_from_target_bytes(
        io.core_handle(),
        item,
        arguments
            .string(0)
            .expect("show-options argument exists"),
    );
    let (option_name, array_key) =
        match options_match_name(&build_c_string_or_fatal(|value| value.bytes(&argument))) {
            Ok(matched) => matched,
            Err(error) => {
                let quiet = arguments.flag_count(b'q') != 0;
                if !quiet {
                    let what: &[u8] = if error == OptionMatchError::Ambiguous {
                        b"ambiguous option: "
                    } else {
                        b"invalid option: "
                    };
                    cmdq_error_fmt(item, |message| {
                        message.bytes(what);
                        message.bytes(&argument);
                    });
                }
                return if quiet { Ok(CmdFlow::Normal) } else { Err(CmdError) };
            }
        };
    let name = option_name.as_ptr();
    let name_bytes = option_name.to_bytes();
    let array_key = array_key
        .as_deref()
        .map(CStr::to_bytes);
    '_fail: {
        match options_scope_from_name(arguments_pointer, window != 0, name, target) {
            Err(error) => {
                if arguments.flag_count(b'q') == 0 {
                    cmdq_error_fmt(item, |message| {
                        message.bytes(
                            error
                                .message()
                                .to_bytes(),
                        )
                    });
                    break '_fail;
                }
            }
            Ok((_, oo)) => {
                // SAFETY: the selected option store remains live during this command.
                let options = &mut *oo;
                o = options.get_only(name_bytes);
                if arguments.flag_count(b'A') != 0 && o.is_null() {
                    o = options.get(name_bytes);
                    parent = 1 as i32;
                } else {
                    parent = 0 as i32;
                }
                if !o.is_null() {
                    if cmd_get_entry(self_0) == &raw const cmd_show_hooks_entry
                        && arguments.flag_count(b'B') != 0
                    {
                        cmd_show_hooks_print_monitor(io.core_handle(), self_0, item, o);
                    } else {
                        print_parent = parent;
                        if array_key.is_none() && options_is_array(o) != 0 && options_array_first(o).is_null() {
                            print_parent = 0 as i32;
                        }
                        cmd_show_options_print(io.core_handle(), self_0, item, o, array_key, print_parent);
                    }
                } else if name_bytes.first() == Some(&b'@') {
                    if arguments.flag_count(b'q') == 0 {
                        cmdq_error_fmt(item, |message| {
                            message.bytes(b"invalid option: ");
                            message.bytes(&argument);
                        });
                        break '_fail;
                    }
                }
            }
        }
        return Ok(CmdFlow::Normal);
    }
    Err(CmdError)
}
unsafe fn cmd_show_options_print(
    core: CoreHandle,
    self_0: *mut cmd,
    item: *mut cmdq_item,
    o: *mut OptionEntry,
    array_key: Option<&[u8]>,
    parent: i32,
) {
    // SAFETY: the command owns its arguments for the duration of this synchronous handler.
    let arguments = &*cmd_get_args(self_0);
    let mut a: *mut OptionArrayItem = ptr::null_mut();
    // SAFETY: option iteration keeps the boxed entry live during this call.
    let entry = &*o;
    let name = entry.name();
    let template = arguments
        .get(b'F')
        .unwrap_or_else(|| bstr::BStr::new(SHOW_OPTIONS_TEMPLATE.to_bytes()));
    let value: CString;
    let mut is_hook: i32 = 0 as i32;
    let mut is_user: i32 = 0 as i32;
    let mut has_value: i32 = 1 as i32;
    let oe: *const OptionDef = options_table_entry(o);
    if let Some(array_key) = array_key {
        value = options_to_string(o, build_c_string_or_fatal(|key| key.bytes(array_key)).as_ptr(), 0 as i32);
    } else if options_is_array(o) != 0 {
        a = options_array_first(o);
        if !a.is_null() {
            while !a.is_null() {
                // SAFETY: array iteration keeps this boxed item live until the next step.
                let item_key = (&*a).key();
                cmd_show_options_print(core, self_0, item, o, Some(&item_key), parent);
                a = options_array_next(a);
            }
            return;
        }
        if arguments
            .get(b'F')
            .is_none()
            && arguments.flag_count(b'v') != 0
        {
            return;
        }
        // An array with no elements prints the same empty value as any other
        // option, so it joins the same owned representation here.
        value = CString::default();
        has_value = 0 as i32;
    } else {
        value = options_to_string(o, ptr::null(), 0 as i32);
    }
    if !oe.is_null()
        && (*oe)
            .flags
            .contains(OptionFlags::HOOK)
    {
        is_hook = 1 as i32;
    } else if oe.is_null() {
        is_user = 1 as i32;
    }
    let ft = format_create_from_target(core, item);
    // SAFETY: `ft` is the live tree returned above and is freed after this borrow ends.
    let tree = &mut *ft;
    tree.add(b"option_name", |message| message.bytes(&name));
    tree.add(b"option_value", |message| message.bytes(value.as_bytes()));
    for (field, field_value) in [
        (b"option_value_only".as_slice(), arguments.flag_count(b'v') as i32),
        (b"option_is_parent".as_slice(), parent),
        (b"option_is_array".as_slice(), options_is_array(o)),
        (b"option_is_string".as_slice(), options_is_string(o)),
        (b"option_is_hook".as_slice(), is_hook),
        (b"option_is_user".as_slice(), is_user),
        (b"option_has_value".as_slice(), has_value),
    ] {
        tree.add(field, |message| write!(message, "{field_value}"));
    }
    if cmd_get_entry(self_0) == &raw const cmd_show_hooks_entry {
        let fire_count = options_get_fire_count(o);
        tree.add(b"hook_fire_count", |message| write!(message, "{fire_count}"));
        let fire_time = options_get_fire_time(o);
        if fire_time != 0 {
            tree.add_time(b"hook_fire_time", fire_time);
        }
    }
    if let Some(array_key) = array_key {
        tree.add(b"option_array_key", |message| message.bytes(array_key));
        tree.add(b"option_has_array_key", |message| message.bytes(b"1"));
    } else {
        tree.add(b"option_array_key", |_| {});
        tree.add(b"option_has_array_key", |message| message.bytes(b"0"));
    }
    let line = tree.expand(template);
    format_free(ft);
    cmdq_print_data(item, &line);
}
unsafe fn cmd_show_hooks_print_monitor(
    core: CoreHandle,
    self_0: *mut cmd,
    item: *mut cmdq_item,
    o: *mut OptionEntry,
) {
    // SAFETY: the command owns its arguments for the duration of this synchronous handler.
    let arguments = &*cmd_get_args(self_0);
    let mut r#type: monitor_type = monitor_type::MONITOR_SESSION;
    let mut format: *const ::core::ffi::c_char = ptr::null();
    let mut id: i32 = 0;
    let value = hooks_monitor_to_string(o);
    if value.is_null() {
        return;
    }
    if hooks_monitor_get(o, &raw mut r#type, &raw mut id, &raw mut format) == 0 {
        free(value as *mut ::core::ffi::c_void);
        return;
    }
    let template = arguments
        .get(b'F')
        .unwrap_or_else(|| bstr::BStr::new(SHOW_HOOKS_MONITOR_TEMPLATE.to_bytes()));
    let target = match r#type {
        monitor_type::MONITOR_SESSION => BString::default(),
        monitor_type::MONITOR_PANE => BString::from(format!("%{id}").into_bytes()),
        monitor_type::MONITOR_ALL_PANES => BString::from(b"%*"),
        monitor_type::MONITOR_WINDOW => BString::from(format!("@{id}").into_bytes()),
        monitor_type::MONITOR_ALL_WINDOWS => BString::from(b"@*"),
        _ => BString::default(),
    };
    // SAFETY: option iteration keeps the boxed entry live during this call.
    let name = (&*o).name();
    let ft = format_create_from_target(core, item);
    // SAFETY: `ft` is the live tree returned above and is freed after this borrow ends.
    let tree = &mut *ft;
    let from_ptr = CStr::from_ptr;
    tree.add(b"option_name", |message| message.bytes(&name));
    tree.add(b"option_value", |message| message.bytes(from_ptr(value).to_bytes()));
    for (field, field_value) in [
        (b"option_value_only".as_slice(), 0),
        (b"option_is_parent".as_slice(), 0),
        (b"option_is_array".as_slice(), 0),
        (b"option_is_string".as_slice(), 1),
        (b"option_is_hook".as_slice(), 1),
        (b"option_is_user".as_slice(), 1),
        (b"option_has_value".as_slice(), 1),
    ] {
        tree.add(field, |message| write!(message, "{field_value}"));
    }
    tree.add(b"option_array_key", |_| {});
    tree.add(b"option_has_array_key", |message| message.bytes(b"0"));
    tree.add(b"hook_monitor_target", |message| message.bytes(&target));
    tree.add(b"hook_monitor_format", |message| message.bytes(from_ptr(format).to_bytes()));
    let fire_count = hooks_monitor_get_fire_count(o);
    tree.add(b"hook_fire_count", |message| write!(message, "{fire_count}"));
    let fire_time = hooks_monitor_get_fire_time(o);
    if fire_time != 0 {
        tree.add_time(b"hook_fire_time", fire_time);
    }
    let line = tree.expand(template);
    format_free(ft);
    cmdq_print_data(item, &line);
    free(value as *mut ::core::ffi::c_void);
}
unsafe fn cmd_show_options_all(
    core: CoreHandle,
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    scope: OptionScope,
    mut oo: *mut OptionStore,
) -> CmdResult {
    // SAFETY: the command owns its arguments for the duration of this synchronous handler.
    let arguments = &*cmd_get_args(self_0);
    let mut o: *mut OptionEntry = ptr::null_mut();
    let mut parent: i32 = 0;
    let mut is_user_hook: i32 = 0;
    o = options_first(oo);
    while !o.is_null() {
        if options_table_entry(o).is_null() {
            // SAFETY: option iteration keeps the boxed entry live until the next step.
            let name = (&*o).name();
            is_user_hook = 0 as i32;
            if name.first() == Some(&b'@') {
                if hooks_is_event(build_c_string_or_fatal(|value| value.bytes(&name)).as_ptr()) != 0
                    || !options_get_monitor_data(o).is_null()
                {
                    is_user_hook = 1 as i32;
                }
            }
            if cmd_get_entry(self_0) != &raw const cmd_show_hooks_entry {
                if is_user_hook == 0 || arguments.flag_count(b'H') != 0 {
                    cmd_show_options_print(core, self_0, item, o, None, 0 as i32);
                }
            } else if is_user_hook != 0 {
                cmd_show_options_print(core, self_0, item, o, None, 0 as i32);
            }
        }
        o = options_next(o);
    }
    for oe in OPTIONS_TABLE {
        if !(*oe)
            .scope
            .contains(scope)
        {
            continue;
        }
        let showing_hooks = cmd_get_entry(self_0) == &raw const cmd_show_hooks_entry;
        let is_hook = (*oe)
            .flags
            .contains(OptionFlags::HOOK);
        if (showing_hooks && !is_hook) || (!showing_hooks && arguments.flag_count(b'H') == 0 && is_hook) {
            continue;
        }
        // SAFETY: the selected option store remains live during this command.
        let options = &mut *oo;
        o = options.get_only(
            (*oe)
                .name
                .to_bytes(),
        );
        parent = 0;
        if o.is_null() {
            if arguments.flag_count(b'A') == 0 {
                continue;
            }
            o = options.get(
                (*oe)
                    .name
                    .to_bytes(),
            );
            if o.is_null() {
                continue;
            }
            parent = 1;
        }
        cmd_show_options_print(core, self_0, item, o, None, parent);
    }
    Ok(CmdFlow::Normal)
}
