use crate::app::server::server_proc;
pub use crate::app::server_client::Client;
use crate::app::server_client::{
    server_client_check_nested, server_client_get_cwd, server_client_open, server_client_set_flags,
    server_client_set_key_table, server_client_set_session,
};
use crate::command::cmd_attach_session::cmd_attach_session;
pub use crate::command::cmd_find::FindState;
use crate::command::cmd_find::cmd_find_from_session;
use crate::config::options::OptionStore;
use crate::environment::Environment;
pub use crate::mux::session::{
    Session, session_create, session_destroy, session_find, session_group, session_group_add,
    session_group_contains, session_group_find, session_group_new, session_group_synchronize_to, session_select,
};
use crate::mux::window::winlinks_first;
use crate::platform::libc_bindings::{free, sscanf, tcgetattr};
pub use crate::process::proc::MessageType;
use std::ffi::CStr;
use std::ptr;

use crate::command::arguments::Args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::format::format_single;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::app::tmux::{check_name, clean_name};
use crate::command::cmd::cmd_get_args;
use crate::command::cmd::{CMD_TARGET_SESSION_USAGE, CmdEntryFlags};
use crate::command::cmd_queue::QueueStateFlags;
use crate::config::cfg::{ConfigState, cfg_show_causes};
use crate::config::options::{OptionOwner, OptionScope, number as option_number, string as option_string};
use crate::environment::environ_update;
use crate::events::{Notification, NotificationData, events_fire};
use crate::mux::spawn::{SpawnContext, spawn_window};
use crate::platform::bytes::build_c_string_or_fatal;
pub use crate::platform::libc_bindings::{
    USHRT_MAX, termios, termios_input_speed as C2Rust_Unnamed_0, termios_output_speed as C2Rust_Unnamed,
};
use bstr::BString;
use std::ffi::CString;

pub const NEW_SESSION_TEMPLATE: &CStr = c"#{session_name}:";
pub static cmd_new_session_entry: CommandEntry = CommandEntry {
    name: c"new-session",
    alias: Some(c"new"),
    args: ArgumentParseSpec {
        template: c"Ac:dDe:EF:f:n:Ps:t:x:Xy:",
        lower: 0,
        upper: -1,
        cb: None,
    },
    usage: c"[-AdDEPX] [-c start-directory] [-e environment] [-F format] [-f flags] [-n window-name] [-s session-name] [-t target-session] [-x width] [-y height] [shell-command [argument ...]]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::START_SERVER,
    exec: cmd_new_session_exec,
};
pub static cmd_has_session_entry: CommandEntry = CommandEntry {
    name: c"has-session",
    alias: Some(c"has"),
    args: ArgumentParseSpec {
        template: c"t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: CMD_TARGET_SESSION_USAGE,
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_new_session_exec,
};

unsafe fn cmd_new_session_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    let args: *mut Args = cmd_get_args((command as *const Command).cast_mut());
    // SAFETY: command arguments outlive this handler and are only read here.
    let arguments = &*args;
    let mut current: *mut FindState = ctx.current();
    let target = ctx.target();
    let mut c: *mut Client = ctx.client();
    let core = ctx.core_handle();
    let no_session: *mut Session = ptr::null_mut();
    let no_winlink = ptr::null_mut();
    let no_pane = ptr::null_mut();
    let item = ctx.item_id();
    let expand_name_format = |format| format_single(core, item, format, c, no_session, no_winlink, no_pane);
    let argument_c_string = |flag| {
        arguments
            .get(flag)
            .map(|value| build_c_string_or_fatal(|output| output.bytes(value)))
    };
    let c_string_pointer = |value: &Option<CString>| match value {
        Some(value) => value.as_ptr(),
        None => ptr::null(),
    };
    let mut s: *mut Session = ptr::null_mut();
    let mut r#as: *mut Session = ptr::null_mut();
    let mut groupwith: *mut Session = ptr::null_mut();
    let mut options: Option<Box<OptionStore>> = None;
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
    let mut session_cwd: Option<BString> = None;
    let mut window_name: Option<BString> = None;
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
    let mut sc = SpawnContext::default();
    let mut hook_target = FindState::default();
    if ptr::eq(command.entry(), &cmd_has_session_entry) {
        return Ok(CmdFlow::Normal);
    }
    if arguments.flag_count(b't') != 0 && (count != 0 || arguments.flag_count(b'n') != 0) {
        ctx.error_fmt(|message| message.bytes(b"command or window name given with target"));
        return Err(CmdError);
    }
    if let Some(name_format) = arguments.get(b'n') {
        let expanded = expand_name_format(name_format);
        if !check_name(&expanded) {
            ctx.error_fmt(|message| {
                message.bytes(b"invalid window name: ");
                message.bytes(&expanded);
            });
            return Err(CmdError);
        }
        window_name = clean_name(&expanded, false);
    }
    '_fail: {
        if let Some(name_format) = arguments.get(b's') {
            let expanded = expand_name_format(name_format);
            if !check_name(&expanded) {
                ctx.error_fmt(|message| {
                    message.bytes(b"invalid session name: ");
                    message.bytes(&expanded);
                });
                break '_fail;
            } else {
                session_name = clean_name(&expanded, false);
            }
        }
        if arguments.flag_count(b'A') != 0 {
            if let Some(name) = &session_name {
                r#as = session_find(ctx.core(), name);
            } else {
                r#as = target.session();
            }
            if !r#as.is_null() {
                let working_directory = argument_c_string(b'c');
                let flags = argument_c_string(b'f');
                let session = &*r#as;
                let session_name = build_c_string_or_fatal(|value| value.bytes(&session.name));
                let result = cmd_attach_session(
                    ctx,
                    session_name.as_ptr(),
                    arguments.flag_count(b'D') as i32,
                    arguments.flag_count(b'X') as i32,
                    0 as i32,
                    c_string_pointer(&working_directory),
                    arguments.flag_count(b'E') as i32,
                    c_string_pointer(&flags),
                );
                return result;
            }
        }
        if let Some(duplicate_name) = &session_name
            && !session_find(ctx.core(), duplicate_name).is_null()
        {
            ctx.error_fmt(|message| {
                message.bytes(b"duplicate session: ");
                message.bytes(duplicate_name);
            });
        } else {
            let group = arguments.get(b't');
            if let Some(group) = group {
                groupwith = target.session();
                if groupwith.is_null() {
                    sg = session_group_find(ctx.core_handle(), group);
                } else {
                    sg = session_group_contains(groupwith);
                }
                if !sg.is_null() {
                    let session_group = &*sg;
                    let name = session_group
                        .name
                        .as_slice();
                    group_prefix = Some(name.into());
                } else if !groupwith.is_null() {
                    let grouped_session = &*groupwith;
                    let name = grouped_session
                        .name
                        .as_slice();
                    group_prefix = Some(name.into());
                } else if !check_name(group) {
                    ctx.error_fmt(|message| {
                        message.bytes(b"invalid session group name: ");
                        message.bytes(group);
                    });
                    break '_fail;
                } else {
                    group_prefix = clean_name(group, false);
                }
            }
            detached = arguments.flag_count(b'd') as i32;
            if c.is_null() {
                detached = 1 as i32;
            } else if (*c)
                .flags
                .intersects(crate::app::server_client::ClientFlags::CONTROL)
            {
                is_control = 1 as i32;
            }
            already_attached = 0 as i32;
            if !c.is_null()
                && !(*c)
                    .session()
                    .is_null()
            {
                already_attached = 1 as i32;
            }
            if let Some(cwd_format) = arguments.get(b'c') {
                session_cwd = Some(expand_name_format(cwd_format));
            } else {
                session_cwd = Some(server_client_get_cwd(c, ptr::null_mut()));
            }
            if detached == 0
                && already_attached == 0
                && (*c).fd != -1 as i32
                && !(*c)
                    .flags
                    .intersects(crate::app::server_client::ClientFlags::CONTROL)
            {
                if server_client_check_nested(ctx.client()) {
                    ctx.error_fmt(|message| {
                        message.bytes(b"sessions should be nested with care, unset $TMUX to force")
                    });
                    break '_fail;
                } else {
                    if tcgetattr((*c).fd, &raw mut tio) != 0 as i32 {
                        crate::fatal!(nix::errno::Errno::last(), "tcgetattr failed");
                    }
                    tiop = &raw mut tio;
                }
            } else {
                tiop = ptr::null_mut();
            }
            if detached == 0 && already_attached == 0 {
                if let Err(open_cause) = server_client_open(c) {
                    ctx.error_fmt(|message| {
                        message.bytes(b"open terminal failed: ");
                        message.bytes(&open_cause);
                    });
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
                    ctx.error_fmt(|message| {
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
            {
                let core_state = ctx.core();
                if detached == 0 && is_control == 0 {
                    sx = (*c)
                        .tty
                        .width;
                    sy = (*c)
                        .tty
                        .height;
                    if sy > 0 as u32 && option_number(core_state, OptionOwner::GlobalSession, b"status") != 0 {
                        sy -= 1;
                    }
                } else {
                    let default_size = option_string(core_state, OptionOwner::GlobalSession, b"default-size");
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
            }
            if sx == 0 as u32 {
                sx = 1 as u32;
            }
            if sy == 0 as u32 {
                sy = 1 as u32;
            }
            options = Some(Box::new(OptionStore::new(Some(OptionScope::SESSION))));
            if arguments.flag_count(b'x') != 0 || arguments.flag_count(b'y') != 0 {
                if arguments.flag_count(b'x') == 0 {
                    dsx = sx;
                }
                if arguments.flag_count(b'y') == 0 {
                    dsy = sy;
                }
                let session_options = options
                    .as_deref_mut()
                    .expect("new session options were just created");
                let default_size = format!("{dsx}x{dsy}");
                session_options.set_string(b"default-size", default_size.as_bytes(), false);
            }
            let mut environment = Box::<Environment>::default();
            if !c.is_null() && arguments.flag_count(b'E') == 0 {
                environ_update(
                    core.state()
                        .options(OptionOwner::GlobalSession),
                    &(*c).environ,
                    &mut environment,
                );
            }
            for value in arguments.flag_values(b'e') {
                let variable = value
                    .string()
                    .expect("environment flag must be a string");
                environment.put(variable, false);
            }
            s = session_create(
                ctx.io()
                    .model_handle(),
                group_prefix
                    .as_ref()
                    .map(|value| value.as_slice()),
                session_name
                    .as_ref()
                    .map(|value| value.as_slice()),
                session_cwd
                    .as_ref()
                    .map(|value| value.as_slice()),
                environment,
                options
                    .take()
                    .expect("new session options were initialized"),
                tiop,
            );
            sc.set_session(s.as_ref());
            sc.name = window_name;
            sc.set_arguments(arguments);
            sc.index = -1 as i32;
            sc.cwd = arguments
                .get(b'c')
                .map(BString::from);
            sc.flags = 0 as i32;
            let spawn_client = if detached == 0 { c } else { ptr::null_mut() };
            if spawn_window(&raw mut sc, &raw mut cause, Some(ctx.item_id()), spawn_client).is_null() {
                session_destroy(s, 0 as i32, b"cmd_new_session_exec\0".as_ptr() as *const ::core::ffi::c_char);
                ctx.error_fmt(|message| {
                    message.bytes(b"create window failed: ");
                    message.c_str(cause);
                });
                free(cause as *mut ::core::ffi::c_void);
            } else {
                if group.is_some() {
                    if sg.is_null() {
                        if !groupwith.is_null() {
                            let grouped_session = &*groupwith;
                            sg = session_group_new(
                                ctx.core_handle(),
                                grouped_session
                                    .name
                                    .as_slice(),
                            );
                            session_group_add(sg, groupwith);
                        } else {
                            let group = group.expect("group flag was present");
                            sg = session_group_new(ctx.core_handle(), group);
                        }
                    }
                    session_group_add(sg, s);
                    session_group_synchronize_to(s);
                    session_select(s, (*winlinks_first(&raw mut (*s).windows)).idx);
                }
                events_fire(Notification::SessionCreated(NotificationData::for_session(&mut *s)));
                if detached == 0 {
                    if let Some(flags) = arguments.get(b'f') {
                        server_client_set_flags(c, flags);
                    }
                    if already_attached == 0 {
                        if !(*c)
                            .flags
                            .intersects(crate::app::server_client::ClientFlags::CONTROL)
                        {
                            let _ = (*c).send(&mut *server_proc(), MessageType::MSG_READY, &[]);
                        }
                    } else if !(*c)
                        .session()
                        .is_null()
                    {
                        let previous_session = (&*c).session();
                        (&mut *c).set_last_session(previous_session.as_ref());
                    }
                    server_client_set_session(c, s);
                    if !ctx
                        .flags()
                        .contains(QueueStateFlags::REPEAT)
                    {
                        server_client_set_key_table(c, ptr::null());
                    }
                }
                if arguments.flag_count(b'P') != 0 {
                    let template = arguments
                        .get(b'F')
                        .map_or(NEW_SESSION_TEMPLATE.to_bytes(), AsRef::as_ref);
                    let session = &*s;
                    let current_winlink = session.current();
                    let expanded = format_single(core, ctx.item_id(), template, c, s, current_winlink, no_pane);
                    ctx.print_data(&expanded);
                }
                if detached == 0 {
                    (*c).flags
                        .insert(crate::app::server_client::ClientFlags::ATTACHED);
                }
                if arguments.flag_count(b'd') == 0 {
                    cmd_find_from_session(&mut *current, s, FindFlags::empty());
                }
                cmd_find_from_session(&mut hook_target, s, FindFlags::empty());
                ctx.insert_hook(Some(&hook_target), |name| name.bytes(b"after-new-session"));
                if core
                    .state()
                    .with_config_state(ConfigState::is_finished)
                {
                    cfg_show_causes(s);
                }
                return Ok(CmdFlow::Normal);
            }
        }
    }
    Err(CmdError)
}
