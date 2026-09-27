pub use crate::app::server_client::client;
use crate::app::server_client::{
    server_client_check_nested, server_client_get_cwd, server_client_open, server_client_set_flags,
    server_client_set_key_table, server_client_set_session,
};
use crate::command::cmd_attach_session::cmd_attach_session;
use crate::command::cmd_find::cmd_find_from_session;
pub use crate::command::cmd_find::cmd_find_state;
use crate::config::options::OptionStore;
use crate::environment::{self as environment, Environment, environ_create};
pub use crate::mux::session::{
    session, session_create, session_destroy, session_find, session_group, session_group_add,
    session_group_contains, session_group_find, session_group_new, session_group_synchronize_to, session_select,
};
use crate::mux::window::winlinks_first;
use crate::platform::libc_bindings::{free, sscanf, strcmp, strtonum, tcgetattr};
pub use crate::process::proc::msgtype;
use crate::process::proc::proc_send;
use std::{mem, ptr};

use crate::command::arguments::Args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::cmdq_get_client;
pub use crate::command::cmd_queue::cmdq_item;
use crate::format::format_single;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

use crate::app::log::fatal;
use crate::app::tmux::global_s_options;
use crate::app::tmux::{check_name, clean_name};
use crate::command::arguments::{args_count, args_flag_values, args_get, args_has, args_to_vector};
use crate::command::cmd::{CMD_TARGET_SESSION_USAGE, CmdEntryFlags};
use crate::command::cmd::{cmd_free_argv, cmd_get_args};
use crate::command::cmd_queue::{
    QueueStateFlags, cmdq_error_fmt, cmdq_get_current, cmdq_get_flags, cmdq_get_target, cmdq_insert_hook,
    cmdq_print_c_str,
};
use crate::config::cfg::{cfg_finished, cfg_show_causes};
use crate::config::options::{
    OptionParent, options_create, options_get_number, options_get_string, options_set_string_value,
};
use crate::environment::environ_update;
use crate::events::events_fire_session;
use crate::mux::spawn::{spawn_context, spawn_window};
use crate::platform::bytes::build_c_string_or_fatal;
pub use crate::platform::libc_bindings::{
    USHRT_MAX, termios, termios_input_speed as C2Rust_Unnamed_0, termios_output_speed as C2Rust_Unnamed,
};
use crate::platform::xmalloc::xstrdup;
pub const CLIENT_ATTACHED: i32 = 0x80 as i32;
pub const CLIENT_CONTROL: i32 = 0x2000 as i32;
pub const NEW_SESSION_TEMPLATE: [::core::ffi::c_char; 17] =
    unsafe { mem::transmute::<[u8; 17], [::core::ffi::c_char; 17]>(*b"#{session_name}:\0") };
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
    let mut current: *mut cmd_find_state = cmdq_get_current(item);
    let target = cmdq_get_target(item);
    let mut c: *mut client = cmdq_get_client(item);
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
    let mut errstr: *const ::core::ffi::c_char = ptr::null();
    let mut template: *const ::core::ffi::c_char = ptr::null();
    let mut group: *const ::core::ffi::c_char = ptr::null();
    let mut tmp: *const ::core::ffi::c_char = ptr::null();
    let mut cause: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut cwd: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut cp: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut ename: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut wname: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut sname: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut prefix: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut detached: i32 = 0;
    let mut already_attached: i32 = 0;
    let mut is_control: i32 = 0 as i32;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    let mut dsx: u32 = 0;
    let mut dsy: u32 = 0;
    let mut count: u32 = args_count(args);
    let mut sc: spawn_context = spawn_context {
        item: ptr::null_mut(),
        s: ptr::null_mut(),
        wl: ptr::null_mut(),
        tc: ptr::null_mut(),
        wp0: ptr::null_mut(),
        layout_cell: None,
        name: ptr::null(),
        argv: ptr::null_mut(),
        argc: 0,
        environ: ptr::null_mut(),
        idx: 0,
        cwd: ptr::null(),
        flags: 0,
    };
    let mut hook_target = cmd_find_state::default();
    if ptr::eq(command.entry(), &cmd_has_session_entry) {
        return Ok(CmdFlow::Normal);
    }
    if args_has(args, b't') != 0 && (count != 0 as u32 || args_has(args, 'n' as u8) != 0) {
        cmdq_error_fmt(item, |message| message.bytes(b"command or window name given with target"));
        return Err(CmdError);
    }
    tmp = args_get(args, 'n' as u8);
    if !tmp.is_null() {
        ename = format_single(io.core_handle(), item, tmp, c, ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
        if check_name(ename) == 0 {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"invalid window name: ");
                message.c_str(ename);
            });
            free(ename as *mut ::core::ffi::c_void);
            return Err(CmdError);
        }
        wname = clean_name(ename, 0 as i32);
        free(ename as *mut ::core::ffi::c_void);
    }
    '_fail: {
        tmp = args_get(args, 's' as u8);
        if !tmp.is_null() {
            ename =
                format_single(io.core_handle(), item, tmp, c, ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
            if check_name(ename) == 0 {
                cmdq_error_fmt(item, |message| {
                    message.bytes(b"invalid session name: ");
                    message.c_str(ename);
                });
                free(ename as *mut ::core::ffi::c_void);
                break '_fail;
            } else {
                sname = clean_name(ename, 0 as i32);
                free(ename as *mut ::core::ffi::c_void);
            }
        }
        if args_has(args, 'A' as u8) != 0 {
            if !sname.is_null() {
                r#as = session_find(sname);
            } else {
                r#as = target.session();
            }
            if !r#as.is_null() {
                let result = cmd_attach_session(
                    io.core_handle(),
                    item,
                    (*r#as)
                        .name
                        .as_ptr(),
                    args_has(args, 'D' as u8),
                    args_has(args, 'X' as u8),
                    0 as i32,
                    args_get(args, 'c' as u8),
                    args_has(args, 'E' as u8),
                    args_get(args, 'f' as u8),
                );
                free(wname as *mut ::core::ffi::c_void);
                free(sname as *mut ::core::ffi::c_void);
                return result;
            }
        }
        if !sname.is_null() && !session_find(sname).is_null() {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"duplicate session: ");
                message.c_str(sname);
            });
        } else {
            group = args_get(args, b't');
            if !group.is_null() {
                groupwith = target.session();
                if groupwith.is_null() {
                    sg = session_group_find(io.core_handle(), group);
                } else {
                    sg = session_group_contains(groupwith);
                }
                if !sg.is_null() {
                    prefix = xstrdup(
                        (*sg)
                            .name
                            .as_ptr(),
                    );
                } else if !groupwith.is_null() {
                    prefix = xstrdup(
                        (*groupwith)
                            .name
                            .as_ptr(),
                    );
                } else if check_name(group) == 0 {
                    cmdq_error_fmt(item, |message| {
                        message.bytes(b"invalid session group name: ");
                        message.c_str(group);
                    });
                    break '_fail;
                } else {
                    prefix = clean_name(group, 0 as i32);
                }
            }
            detached = args_has(args, b'd');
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
            tmp = args_get(args, 'c' as u8);
            if !tmp.is_null() {
                cwd = format_single(
                    io.core_handle(),
                    item,
                    tmp,
                    c,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                );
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
            if args_has(args, 'x' as u8) != 0 {
                tmp = args_get(args, 'x' as u8);
                if strcmp(tmp, b"-\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
                    if !c.is_null() {
                        dsx = (*c)
                            .tty
                            .width;
                    } else {
                        dsx = 80 as u32;
                    }
                } else {
                    dsx = strtonum(tmp, 1 as i64, USHRT_MAX as i64, &raw mut errstr) as u32;
                    if !errstr.is_null() {
                        cmdq_error_fmt(item, |message| {
                            message.bytes(b"width ");
                            message.c_str(errstr);
                        });
                        break '_fail;
                    }
                }
            } else {
                dsx = 80 as u32;
            }
            if args_has(args, 'y' as u8) != 0 {
                tmp = args_get(args, 'y' as u8);
                if strcmp(tmp, b"-\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
                    if !c.is_null() {
                        dsy = (*c)
                            .tty
                            .height;
                    } else {
                        dsy = 24 as u32;
                    }
                } else {
                    dsy = strtonum(tmp, 1 as i64, USHRT_MAX as i64, &raw mut errstr) as u32;
                    if !errstr.is_null() {
                        cmdq_error_fmt(item, |message| {
                            message.bytes(b"height ");
                            message.c_str(errstr);
                        });
                        break '_fail;
                    }
                }
            } else {
                dsy = 24 as u32;
            }
            if detached == 0 && is_control == 0 {
                sx = (*c)
                    .tty
                    .width;
                sy = (*c)
                    .tty
                    .height;
                if sy > 0 as u32
                    && options_get_number(global_s_options, b"status\0".as_ptr() as *const ::core::ffi::c_char)
                        != 0
                {
                    sy -= 1;
                }
            } else {
                tmp = options_get_string(
                    global_s_options,
                    b"default-size\0".as_ptr() as *const ::core::ffi::c_char,
                );
                if sscanf(tmp, b"%ux%u\0".as_ptr() as *const ::core::ffi::c_char, &raw mut sx, &raw mut sy)
                    != 2 as i32
                {
                    sx = dsx;
                    sy = dsy;
                } else {
                    if args_has(args, 'x' as u8) != 0 {
                        sx = dsx;
                    }
                    if args_has(args, 'y' as u8) != 0 {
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
            if args_has(args, 'x' as u8) != 0 || args_has(args, 'y' as u8) != 0 {
                if args_has(args, 'x' as u8) == 0 {
                    dsx = sx;
                }
                if args_has(args, 'y' as u8) == 0 {
                    dsy = sy;
                }
                let default_size = build_c_string_or_fatal(|size| write!(size, "{dsx}x{dsy}"));
                options_set_string_value(options, c"default-size", false, default_size.to_bytes());
            }
            env = environ_create();
            if !c.is_null() && args_has(args, 'E' as u8) == 0 {
                environ_update(global_s_options, (*c).environ, env);
            }
            for value in args_flag_values(args, 'e' as u8) {
                environment::put(env, value.string_ptr(), false);
            }
            s = session_create(io.model_handle(), prefix, sname, cwd, env, options, tiop);
            sc.item = item;
            sc.s = s;
            if detached == 0 {
                sc.tc = c;
            }
            sc.name = wname;
            args_to_vector(args, &raw mut sc.argc, &raw mut sc.argv);
            sc.idx = -1 as i32;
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
                if !group.is_null() {
                    if sg.is_null() {
                        if !groupwith.is_null() {
                            sg = session_group_new(
                                io.core_handle(),
                                (*groupwith)
                                    .name
                                    .as_ptr(),
                            );
                            session_group_add(sg, groupwith);
                        } else {
                            sg = session_group_new(io.core_handle(), group);
                        }
                    }
                    session_group_add(sg, s);
                    session_group_synchronize_to(s);
                    session_select(s, (*winlinks_first(&raw mut (*s).windows)).idx);
                }
                events_fire_session(b"session-created\0".as_ptr() as *const ::core::ffi::c_char, s);
                if detached == 0 {
                    if args_has(args, 'f' as u8) != 0 {
                        server_client_set_flags(c, args_get(args, 'f' as u8));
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
                if args_has(args, 'P' as u8) != 0 {
                    template = args_get(args, b'F');
                    if template.is_null() {
                        template = NEW_SESSION_TEMPLATE.as_ptr();
                    }
                    let session = &*s;
                    cp = format_single(
                        io.core_handle(),
                        item,
                        template,
                        c,
                        s,
                        session.current(),
                        ptr::null_mut(),
                    );
                    cmdq_print_c_str(item, cp);
                    free(cp as *mut ::core::ffi::c_void);
                }
                if detached == 0 {
                    (*c).flags |= CLIENT_ATTACHED as u64;
                }
                if args_has(args, b'd') == 0 {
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
                free(sname as *mut ::core::ffi::c_void);
                free(prefix as *mut ::core::ffi::c_void);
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
    free(sname as *mut ::core::ffi::c_void);
    free(prefix as *mut ::core::ffi::c_void);
    Err(CmdError)
}
