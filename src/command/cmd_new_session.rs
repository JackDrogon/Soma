pub use crate::app::server_client::client;
use crate::app::server_client::{
    server_client_check_nested, server_client_get_cwd, server_client_open, server_client_set_flags,
    server_client_set_key_table, server_client_set_session,
};
use crate::command::cmd_attach_session::cmd_attach_session;
use crate::command::cmd_find::cmd_find_from_session;
pub use crate::command::cmd_find::cmd_find_state;
use crate::config::options::OptionStore;
use crate::environment::{Environment, environ_create};
pub use crate::mux::session::{
    session, session_create, session_destroy, session_find, session_group, session_group_add,
    session_group_contains, session_group_find, session_group_new, session_group_synchronize_to, session_select,
};
use crate::mux::window::winlinks_first;
use crate::platform::libc_bindings::{free, sscanf, tcgetattr};
pub use crate::process::proc::msgtype;
use crate::process::proc::proc_send;
use std::ffi::CStr;
use std::ptr;

use crate::command::arguments::Args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::cmdq_get_client;
pub use crate::command::cmd_queue::cmdq_item;
use crate::format::format_single_bytes;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

use crate::app::log::fatal;
use crate::app::tmux::global_s_options;
use crate::app::tmux::{check_name_bytes, clean_name, clean_name_bytes};
use crate::command::arguments::{args_get, args_to_vector};
use crate::command::cmd::{CMD_TARGET_SESSION_USAGE, CmdEntryFlags};
use crate::command::cmd::{cmd_free_argv, cmd_get_args};
use crate::command::cmd_queue::{
    QueueStateFlags, cmdq_error_fmt, cmdq_get_current, cmdq_get_flags, cmdq_get_target, cmdq_insert_hook,
    cmdq_print_data,
};
use crate::config::cfg::{cfg_finished, cfg_show_causes};
use crate::config::options::{OptionParent, options_create};
use crate::environment::environ_update;
use crate::events::events_fire_session;
use crate::mux::spawn::{spawn_context, spawn_window};
use crate::platform::bytes::build_c_string_or_fatal;
pub use crate::platform::libc_bindings::{
    USHRT_MAX, termios, termios_input_speed as C2Rust_Unnamed_0, termios_output_speed as C2Rust_Unnamed,
};
use crate::platform::xmalloc::xstrdup;
use bstr::BString;
use std::ffi::CString;
pub const CLIENT_ATTACHED: i32 = 0x80 as i32;
pub const CLIENT_CONTROL: i32 = 0x2000 as i32;
pub const NEW_SESSION_TEMPLATE: &CStr = c"#{session_name}:";
pub static cmd_new_session_entry: cmd_entry = cmd_entry {
    name: c"new-session",
    alias: Some(c"new"),
    args: args_parse {
        template: c"Ac:dDe:EF:f:n:Ps:t:x:Xy:",
        lower: 0,
        upper: -1,
        cb: None,
    },
    usage: c"[-AdDEPX] [-c start-directory] [-e environment] [-F format] [-f flags] [-n window-name] [-s session-name] [-t target-session] [-x width] [-y height] [shell-command [argument ...]]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::START_SERVER,
    exec: cmd_new_session_exec,
};
pub static cmd_has_session_entry: cmd_entry = cmd_entry {
    name: c"has-session",
    alias: Some(c"has"),
    args: args_parse {
        template: c"t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: CMD_TARGET_SESSION_USAGE,
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_new_session_exec,
};

unsafe fn cmd_new_session_exec(
    command: &Command,
    item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let args: *mut Args = cmd_get_args((command as *const Command).cast_mut());
    // SAFETY: command arguments outlive this handler and are only read here.
    let arguments = &*args;
    let mut current: *mut cmd_find_state = cmdq_get_current(item);
    let target = cmdq_get_target(item);
    let mut c: *mut client = cmdq_get_client(item);
    let core = io.core_handle();
    let no_session: *mut session = ptr::null_mut();
    let no_winlink = ptr::null_mut();
    let no_pane = ptr::null_mut();
    let expand_name_format =
        |format| format_single_bytes(core, item, format, c, no_session, no_winlink, no_pane);
    let bstring_c_string =
        |value: Option<&BString>| value.map(|value| build_c_string_or_fatal(|output| output.bytes(value)));
    let argument_c_string = |flag| {
        arguments
            .get(flag)
            .map(|value| build_c_string_or_fatal(|output| output.bytes(value)))
    };
    let c_string_pointer = |value: &Option<CString>| match value {
        Some(value) => value.as_ptr(),
        None => ptr::null(),
    };
    let mut s: *mut session = ptr::null_mut();
    let mut r#as: *mut session = ptr::null_mut();
    let mut groupwith: *mut session = ptr::null_mut();
    let mut env: *mut Environment = ptr::null_mut();
    let mut options: *mut OptionStore = ptr::null_mut();
    let mut tio: termios = termios {
        c_iflag: 0,
        c_oflag: 0,
        c_cflag: 0,
        c_lflag: 0,
        c_line: 0,
        c_cc: [0; 32],
        c2rust_unnamed: C2Rust_Unnamed_0 {
            __ispeed: 0,
        },
        c2rust_unnamed_0: C2Rust_Unnamed {
            __ospeed: 0,
        },
    };
    let mut tiop: *mut termios = ptr::null_mut();
    let mut sg: *mut session_group = ptr::null_mut();
    let mut cause: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut cwd: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut expanded_cwd: Option<BString> = None;
    let mut wname: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut session_name: Option<BString> = None;
    let mut group_prefix: Option<BString> = None;
    let mut detached: i32 = 0;
    let mut already_attached: i32 = 0;
    let mut is_control: i32 = 0 as i32;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    let mut dsx: u32 = 0;
    let mut dsy: u32 = 0;
    let count = arguments.count();
    let mut sc = spawn_context::default();
    let mut hook_target = cmd_find_state::default();
    if ptr::eq(command.entry(), &cmd_has_session_entry) {
        return Ok(CmdFlow::Normal);
    }
    if arguments.flag_count(b't') != 0 && (count != 0 || arguments.flag_count(b'n') != 0) {
        cmdq_error_fmt(item, |message| message.bytes(b"command or window name given with target"));
        return Err(CmdError);
    }
    if let Some(name_format) = arguments.get(b'n') {
        let expanded = expand_name_format(name_format);
        if !check_name_bytes(&expanded) {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"invalid window name: ");
                message.bytes(&expanded);
            });
            return Err(CmdError);
        }
        wname = clean_name(build_c_string_or_fatal(|value| value.bytes(&expanded)).as_ptr(), 0 as i32);
    }
    '_fail: {
        if let Some(name_format) = arguments.get(b's') {
            let expanded = expand_name_format(name_format);
            if !check_name_bytes(&expanded) {
                cmdq_error_fmt(item, |message| {
                    message.bytes(b"invalid session name: ");
                    message.bytes(&expanded);
                });
                break '_fail;
            } else {
                session_name = clean_name_bytes(&expanded, false);
            }
        }
        if arguments.flag_count(b'A') != 0 {
            if let Some(name) = &session_name {
                r#as = session_find(build_c_string_or_fatal(|value| value.bytes(name)).as_ptr());
            } else {
                r#as = target.session();
            }
            if !r#as.is_null() {
                let working_directory = argument_c_string(b'c');
                let flags = argument_c_string(b'f');
                let session = &*r#as;
                let session_name = CStr::as_ptr(&session.name);
                let result = cmd_attach_session(
                    io.core_handle(),
                    item,
                    session_name,
                    arguments.flag_count(b'D') as i32,
                    arguments.flag_count(b'X') as i32,
                    0 as i32,
                    c_string_pointer(&working_directory),
                    arguments.flag_count(b'E') as i32,
                    c_string_pointer(&flags),
                );
                free(wname as *mut ::core::ffi::c_void);
                return result;
            }
        }
        if let Some(duplicate_name) = &session_name
            && !session_find(build_c_string_or_fatal(|value| value.bytes(duplicate_name)).as_ptr()).is_null()
        {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"duplicate session: ");
                message.bytes(duplicate_name);
            });
        } else {
            let group = arguments.get(b't');
            if let Some(group) = group {
                groupwith = target.session();
                if groupwith.is_null() {
                    sg = session_group_find(
                        io.core_handle(),
                        build_c_string_or_fatal(|value| value.bytes(group)).as_ptr(),
                    );
                } else {
                    sg = session_group_contains(groupwith);
                }
                if !sg.is_null() {
                    let session_group = &*sg;
                    let name = session_group
                        .name
                        .as_bytes();
                    group_prefix = Some(name.into());
                } else if !groupwith.is_null() {
                    let grouped_session = &*groupwith;
                    let name = grouped_session
                        .name
                        .as_bytes();
                    group_prefix = Some(name.into());
                } else if !check_name_bytes(group) {
                    cmdq_error_fmt(item, |message| {
                        message.bytes(b"invalid session group name: ");
                        message.bytes(group);
                    });
                    break '_fail;
                } else {
                    group_prefix = clean_name_bytes(group, false);
                }
            }
            detached = arguments.flag_count(b'd') as i32;
            if c.is_null() {
                detached = 1 as i32;
            } else if (*c).flags & CLIENT_CONTROL as u64 != 0 {
                is_control = 1 as i32;
            }
            already_attached = 0 as i32;
            if !c.is_null()
                && !(*c)
                    .session
                    .is_null()
            {
                already_attached = 1 as i32;
            }
            if let Some(cwd_format) = arguments.get(b'c') {
                expanded_cwd = Some(expand_name_format(cwd_format));
            } else {
                cwd = xstrdup(server_client_get_cwd(c, ptr::null_mut()));
            }
            if detached == 0
                && already_attached == 0
                && (*c).fd != -1 as i32
                && !(*c).flags & CLIENT_CONTROL as u64 != 0
            {
                if server_client_check_nested(cmdq_get_client(item)) != 0 {
                    cmdq_error_fmt(item, |message| {
                        message.bytes(b"sessions should be nested with care, unset $TMUX to force")
                    });
                    break '_fail;
                } else {
                    if tcgetattr((*c).fd, &raw mut tio) != 0 as i32 {
                        fatal(b"tcgetattr failed\0".as_ptr() as *const ::core::ffi::c_char);
                    }
                    tiop = &raw mut tio;
                }
            } else {
                tiop = ptr::null_mut();
            }
            if detached == 0 && already_attached == 0 {
                if server_client_open(c, &raw mut cause) != 0 as i32 {
                    cmdq_error_fmt(item, |message| {
                        message.bytes(b"open terminal failed: ");
                        message.c_str(cause);
                    });
                    free(cause as *mut ::core::ffi::c_void);
                    break '_fail;
                }
            }
            let (client_width, client_height) = if c.is_null() {
                (80, 24)
            } else {
                let tty = &(*c).tty;
                (tty.width, tty.height)
            };
            let parse_dimension = |flag, default_value, client_value, label: &[u8]| {
                let parsed = if arguments.flag_count(flag) == 0 {
                    Ok(default_value)
                } else if matches!(arguments.get(flag), Some(value) if value == b"-") {
                    Ok(client_value)
                } else {
                    arguments
                        .number(flag, 1, USHRT_MAX as i64)
                        .map(|value| value as u32)
                };
                parsed.map_err(|error| {
                    cmdq_error_fmt(item, |message| {
                        message.bytes(label);
                        message.bytes(error);
                    });
                })
            };
            dsx = match parse_dimension(b'x', 80, client_width, b"width ") {
                Ok(value) => value,
                Err(()) => break '_fail,
            };
            dsy = match parse_dimension(b'y', 24, client_height, b"height ") {
                Ok(value) => value,
                Err(()) => break '_fail,
            };
            // SAFETY: global session options live on this role thread and are only borrowed in this block.
            let global_options = &mut *global_s_options;
            if detached == 0 && is_control == 0 {
                sx = (*c)
                    .tty
                    .width;
                sy = (*c)
                    .tty
                    .height;
                if sy > 0 as u32 && global_options.number(b"status") != 0 {
                    sy -= 1;
                }
            } else {
                let default_size = global_options.string(b"default-size");
                if sscanf(
                    build_c_string_or_fatal(|value| value.bytes(&default_size)).as_ptr(),
                    b"%ux%u\0".as_ptr() as *const ::core::ffi::c_char,
                    &raw mut sx,
                    &raw mut sy,
                ) != 2 as i32
                {
                    sx = dsx;
                    sy = dsy;
                } else {
                    if arguments.flag_count(b'x') != 0 {
                        sx = dsx;
                    }
                    if arguments.flag_count(b'y') != 0 {
                        sy = dsy;
                    }
                }
            }
            if sx == 0 as u32 {
                sx = 1 as u32;
            }
            if sy == 0 as u32 {
                sy = 1 as u32;
            }
            options = options_create(Some(OptionParent::GlobalSession));
            if arguments.flag_count(b'x') != 0 || arguments.flag_count(b'y') != 0 {
                if arguments.flag_count(b'x') == 0 {
                    dsx = sx;
                }
                if arguments.flag_count(b'y') == 0 {
                    dsy = sy;
                }
                // SAFETY: this newly created option store is uniquely owned by the session under construction.
                let session_options = &mut *options;
                let default_size = format!("{dsx}x{dsy}");
                session_options.set_string(b"default-size", default_size.as_bytes(), false);
            }
            env = environ_create();
            if !c.is_null() && arguments.flag_count(b'E') == 0 {
                environ_update(global_s_options, (*c).environ, env);
            }
            // SAFETY: this newly created environment is uniquely owned by the session under construction.
            let environment = &mut *env;
            for value in arguments.flag_values(b'e') {
                let variable = value
                    .string()
                    .expect("environment flag must be a string");
                environment.put_bytes(variable, false);
            }
            let prefix = bstring_c_string(group_prefix.as_ref());
            let name = bstring_c_string(session_name.as_ref());
            let session_cwd = bstring_c_string(expanded_cwd.as_ref());
            s = session_create(
                io.model_handle(),
                c_string_pointer(&prefix),
                c_string_pointer(&name),
                session_cwd
                    .as_ref()
                    .map_or(cwd, |value| value.as_ptr()),
                env,
                options,
                tiop,
            );
            sc.item = item;
            sc.set_session(s.as_ref());
            if detached == 0 {
                sc.client = c;
            }
            sc.name = wname;
            args_to_vector(args, &raw mut sc.argc, &raw mut sc.argv);
            sc.index = -1 as i32;
            sc.cwd = args_get(args, 'c' as u8);
            sc.flags = 0 as i32;
            if spawn_window(&raw mut sc, &raw mut cause).is_null() {
                session_destroy(s, 0 as i32, b"cmd_new_session_exec\0".as_ptr() as *const ::core::ffi::c_char);
                cmdq_error_fmt(item, |message| {
                    message.bytes(b"create window failed: ");
                    message.c_str(cause);
                });
                free(cause as *mut ::core::ffi::c_void);
            } else {
                if group.is_some() {
                    if sg.is_null() {
                        if !groupwith.is_null() {
                            let grouped_session = &*groupwith;
                            let group_name = CStr::as_ptr(&grouped_session.name);
                            sg = session_group_new(io.core_handle(), group_name);
                            session_group_add(sg, groupwith);
                        } else {
                            let group = group.expect("group flag was present");
                            let group = build_c_string_or_fatal(|value| value.bytes(group));
                            sg = session_group_new(io.core_handle(), group.as_ptr());
                        }
                    }
                    session_group_add(sg, s);
                    session_group_synchronize_to(s);
                    session_select(s, (*winlinks_first(&raw mut (*s).windows)).idx);
                }
                events_fire_session(b"session-created\0".as_ptr() as *const ::core::ffi::c_char, s);
                if detached == 0 {
                    if let Some(flags) = arguments.get(b'f') {
                        server_client_set_flags(c, build_c_string_or_fatal(|value| value.bytes(flags)).as_ptr());
                    }
                    if already_attached == 0 {
                        if !(*c).flags & CLIENT_CONTROL as u64 != 0 {
                            proc_send((*c).peer, msgtype::MSG_READY, -1 as i32, ptr::null(), 0 as usize);
                        }
                    } else if !(*c)
                        .session
                        .is_null()
                    {
                        (*c).last_session = (*c).session;
                    }
                    server_client_set_session(c, s);
                    if !cmdq_get_flags(item).contains(QueueStateFlags::REPEAT) {
                        server_client_set_key_table(c, ptr::null());
                    }
                }
                if arguments.flag_count(b'P') != 0 {
                    let template = arguments
                        .get(b'F')
                        .map_or(NEW_SESSION_TEMPLATE.to_bytes(), AsRef::as_ref);
                    let session = &*s;
                    let current_winlink = session.current();
                    let expanded = format_single_bytes(core, item, template, c, s, current_winlink, no_pane);
                    cmdq_print_data(item, &expanded);
                }
                if detached == 0 {
                    (*c).flags |= CLIENT_ATTACHED as u64;
                }
                if arguments.flag_count(b'd') == 0 {
                    cmd_find_from_session(&mut *current, s, FindFlags::empty());
                }
                cmd_find_from_session(&mut hook_target, s, FindFlags::empty());
                cmdq_insert_hook(s, item, Some(&hook_target), |name| name.bytes(b"after-new-session"));
                if cfg_finished != 0 {
                    cfg_show_causes(s);
                }
                if !sc
                    .argv
                    .is_null()
                {
                    cmd_free_argv(sc.argc, sc.argv);
                }
                free(cwd as *mut ::core::ffi::c_void);
                free(wname as *mut ::core::ffi::c_void);
                return Ok(CmdFlow::Normal);
            }
        }
    }
    if !sc
        .argv
        .is_null()
    {
        cmd_free_argv(sc.argc, sc.argv);
    }
    free(cwd as *mut ::core::ffi::c_void);
    free(wname as *mut ::core::ffi::c_void);
    Err(CmdError)
}
