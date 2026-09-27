use crate::app::core::CoreHandle;
use crate::app::driver::IoContext;
use crate::app::log::fatalx;
pub use crate::app::server_client::client;
use crate::app::server_client::{server_client_get_cwd, server_client_unref};
use crate::command::cmd_find::cmd_find_from_nothing;
pub use crate::command::cmd_find::cmd_find_state;

use crate::platform::bytes::{build_c_string_or_fatal, c_string_bytes};
use crate::platform::libc_bindings::{free, strtod, toupper};
use crate::platform::xmalloc::{xmemdup, xstrdup};
use std::ptr;

use std::time::Duration;

use bstr::BString;
use tokio::time::Instant;

use crate::command::arguments::Args;
use crate::command::arguments::args_make_commands_prepare;
use crate::command::arguments::{args_make_commands, args_make_commands_free};
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd::{cmd_get_args, cmd_list, cmd_list_free};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{
    cmdq_append, cmdq_continue, cmdq_error_fmt, cmdq_get_client, cmdq_get_command, cmdq_get_state,
    cmdq_get_target, cmdq_get_target_client, cmdq_insert_after, cmdq_print_c_str,
};
pub use crate::format::format_tree;
use crate::format::{format_create_from_target, format_free};
use crate::mux::PaneId;
use crate::mux::model::RunShellKey;
pub use crate::mux::session::session;
use crate::mux::session::{session_add_ref, session_remove_ref};
pub use crate::mux::window::window_mode_entry;
use crate::mux::window::window_pane;
use crate::mux::window::{window_pane_find_by_id, window_pane_set_mode};
use crate::ui::status::status_message_set;
use crate::ui::window_copy::{window_copy_add, window_view_mode};

pub use crate::process::job::job;
use crate::process::job::{JobCallbacks, job_get_status, job_run, job_take_output};
use crate::runtime::deadline::{DeadlineDispatchOrder, DeadlineKind, DeadlineOwner, DueDeadline};

pub use crate::command::arguments::args_command_state;

pub use crate::command::arguments::{args_parse, args_parse_type};
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

pub struct cmd_run_shell_data {
    pub(crate) core: CoreHandle,
    pub(crate) key: Option<RunShellKey>,
    pub(crate) deadline_order: DeadlineDispatchOrder,
    pub client: *mut client,
    pub cmd: Option<BString>,
    pub state: *mut args_command_state,
    pub cwd: *mut ::core::ffi::c_char,
    pub item: *mut cmdq_item,
    target: cmd_find_state,
    pub wp_id: i32,
    pub flags: i32,
}

impl cmd_run_shell_data {
    fn session(&self) -> *mut session {
        self.target
            .session()
    }

    fn set_session(&mut self, session: Option<&session>) {
        self.target
            .set_session(session);
    }
}
pub const JOB_NOWAIT: i32 = 0x1 as i32;
pub const JOB_SHOWSTDERR: i32 = 0x10 as i32;
use crate::command::cmd::CmdEntryFlags;
pub static cmd_run_shell_entry: cmd_entry = cmd_entry {
    name: c"run-shell",
    alias: Some(c"run"),
    args: args_parse {
        template: c"bd:Ct:Es:c:",
        lower: 0,
        upper: -1,
        cb: Some(cmd_run_shell_args_parse),
    },
    usage: c"[-bCE] [-c start-directory] [-d delay] [-t target-pane] [shell-command [argument ...]]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_run_shell_exec,
};
unsafe fn cmd_run_shell_args_parse(
    args: *mut Args,
    _idx: u32,
    _cause: *mut *mut ::core::ffi::c_char,
) -> args_parse_type {
    if (&*args).flag_count(b'C') != 0 {
        return args_parse_type::ARGS_PARSE_COMMANDS_OR_STRING;
    }
    return args_parse_type::ARGS_PARSE_STRING;
}
unsafe fn cmd_run_shell_print(cdata: *mut cmd_run_shell_data, message: &[u8]) {
    let message = c_string_bytes(message);
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut fallback = cmd_find_state::default();
    let mut wme: *mut window_mode_entry = ptr::null_mut();
    if (*cdata).wp_id != -1 as i32 {
        wp = window_pane_find_by_id(PaneId::new((*cdata).wp_id as u32));
    }
    if wp.is_null() {
        if !(*cdata)
            .item
            .is_null()
        {
            cmdq_print_c_str((*cdata).item, build_c_string_or_fatal(|output| output.bytes(message)).as_ptr());
            return;
        }
        if !(*cdata)
            .client
            .is_null()
        {
            let client = &*(*cdata).client;
            if !client
                .session
                .is_null()
            {
                let session = &*client.session;
                let current_winlink = &*session.current();
                let window = &*current_winlink.window();
                wp = window.active();
            }
        }
        if wp.is_null() && cmd_find_from_nothing(&mut fallback, FindFlags::empty()) == 0 as i32 {
            wp = fallback.pane();
        }
        if wp.is_null() {
            return;
        }
    }
    wme = (*wp).current_mode();
    if wme.is_null() || !ptr::eq((*wme).mode, &window_view_mode) {
        window_pane_set_mode(
            wp,
            ptr::null_mut(),
            &raw const window_view_mode,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
        );
    }
    window_copy_add(wp, 1 as i32, |line| line.bytes(message));
}
unsafe fn cmd_run_shell_exec(command: &Command, item: *mut cmdq_item, io: &mut IoContext<'_>) -> CmdResult {
    let command_ptr = (command as *const Command).cast_mut();
    let args: *mut Args = cmd_get_args(command_ptr);
    let arguments = &*args;
    let target = cmdq_get_target(item);
    let mut c: *mut client = cmdq_get_client(item);
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut s: *mut session = target.session();
    let mut wp: *mut window_pane = target.pane();
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut d: f64 = 0.;
    let mut end: *mut ::core::ffi::c_char = ptr::null_mut();
    let wait: i32 = (arguments.flag_count(b'b') == 0) as i32;
    let delay = arguments.get(b'd');
    if let Some(delay) = delay {
        let delay_c = build_c_string_or_fatal(|output| output.bytes(delay));
        d = strtod(delay_c.as_ptr(), &raw mut end);
        if *end as i32 != '\0' as i32 {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"invalid delay time: ");
                message.bytes(delay);
            });
            return Err(CmdError);
        }
    } else if arguments.count() == 0 {
        return Ok(CmdFlow::Normal);
    }
    let core = io.core_handle();
    let deadline_order = core
        .allocate_deadline_order()
        .unwrap_or_else(|_| {
            fatalx(
                b"run-shell deadline order exhausted\0"
                    .as_ptr()
                    .cast(),
            )
        });
    let mut owner = Box::new(cmd_run_shell_data {
        core,
        key: None,
        deadline_order,
        client: ptr::null_mut(),
        cmd: None,
        state: ptr::null_mut(),
        cwd: ptr::null_mut(),
        item: ptr::null_mut(),
        target: cmd_find_state::default(),
        wp_id: 0,
        flags: 0,
    });
    let cdata = owner.as_mut() as *mut cmd_run_shell_data;
    if arguments.flag_count(b'C') == 0 {
        if let Some(command) = arguments.string(0) {
            ft = format_create_from_target(core, item);
            let tree = &mut *ft;
            for index in 1..arguments.count() {
                let key = index.to_string();
                let argument = arguments
                    .string(index)
                    .expect("argument index is in range");
                tree.add(key.as_bytes(), |value| value.bytes(argument));
            }
            (*cdata).cmd = Some(tree.expand(command));
            format_free(ft);
        }
    } else {
        (*cdata).state =
            args_make_commands_prepare(core, command_ptr, item, 0 as u32, ptr::null(), wait, 1 as i32);
    }
    if arguments.flag_count(b't') != 0 && !wp.is_null() {
        (*cdata).wp_id = (*wp)
            .id
            .get() as i32;
    } else {
        (*cdata).wp_id = -1 as i32;
    }
    if wait != 0 {
        (*cdata).client = c;
        (*cdata).item = item;
    } else {
        (*cdata).client = tc;
        (*cdata).flags |= JOB_NOWAIT;
    }
    if !(*cdata)
        .client
        .is_null()
    {
        let client = &mut *(*cdata).client;
        client.references += 1;
    }
    if let Some(cwd) = arguments.get(b'c') {
        (*cdata).cwd = xmemdup(
            cwd.as_ptr()
                .cast(),
            cwd.len(),
        );
    } else {
        (*cdata).cwd = xstrdup(server_client_get_cwd(c, s));
    }
    if arguments.flag_count(b'E') != 0 {
        (*cdata).flags |= JOB_SHOWSTDERR;
    }
    (*cdata).set_session(s.as_ref());
    if !s.is_null() {
        session_add_ref(s, b"cmd_run_shell_exec\0".as_ptr() as *const ::core::ffi::c_char);
    }
    let start_delay = if delay.is_none() {
        Duration::ZERO
    } else {
        // C casts the delay from double to time_t, truncating toward zero.
        let seconds = d as i64;
        let microseconds = ((d - seconds as f64) * f64::from(1_000_000u32)) as i64;
        let total_microseconds = (i128::from(seconds) * 1_000_000 + i128::from(microseconds)).max(0);
        let total_microseconds = u64::try_from(total_microseconds).unwrap_or_else(|_| {
            fatalx(
                b"run-shell delay too large\0"
                    .as_ptr()
                    .cast(),
            )
        });
        Duration::from_micros(total_microseconds)
    };
    let key = core.with_registry(|registry| {
        let key = registry
            .try_insert_run_shell(owner)
            .unwrap_or_else(|_| {
                fatalx(
                    b"run-shell registry full\0"
                        .as_ptr()
                        .cast(),
                )
            });
        registry
            .run_shell_mut(key)
            .expect("newly registered run-shell disappeared")
            .key = Some(key);
        key
    });
    debug_assert_eq!((*cdata).key, Some(key));
    core.try_arm(
        DeadlineOwner::RunShell(key),
        DeadlineKind::RunShell,
        (*cdata).deadline_order,
        Instant::now() + start_delay,
    )
    .unwrap_or_else(|_| {
        fatalx(
            b"out of memory\0"
                .as_ptr()
                .cast(),
        )
    });
    if wait == 0 {
        return Ok(CmdFlow::Normal);
    }
    Ok(CmdFlow::Wait)
}

pub(crate) unsafe fn cmd_run_shell_handle_deadline(io: &mut IoContext<'_>, due: DueDeadline) {
    let DeadlineOwner::RunShell(key) = due.owner else {
        return;
    };
    if due.kind != DeadlineKind::RunShell {
        return;
    }
    let cdata = io
        .core_handle()
        .with_registry(|registry| {
            registry
                .run_shell_mut(key)
                .map(|owner| owner as *mut cmd_run_shell_data)
        });
    if let Some(cdata) = cdata {
        cmd_run_shell_start(cdata, io);
    }
}

unsafe fn cmd_run_shell_start(mut cdata: *mut cmd_run_shell_data, io: &mut crate::app::driver::IoContext<'_>) {
    let mut c: *mut client = (*cdata).client;
    let command = (*cdata)
        .cmd
        .as_deref();
    let mut item: *mut cmdq_item = (*cdata).item;
    let mut new_item: *mut cmdq_item = ptr::null_mut();
    let mut cmdlist: *mut cmd_list = ptr::null_mut();
    let mut error: *mut ::core::ffi::c_char = ptr::null_mut();
    if (*cdata)
        .state
        .is_null()
    {
        let Some(command) = command else {
            if !(*cdata)
                .item
                .is_null()
            {
                cmdq_continue((*cdata).item);
            }
            cmd_run_shell_free(cdata);
            return;
        };
        if job_run(
            io,
            build_c_string_or_fatal(|output| output.bytes(command)).as_ptr(),
            0 as i32,
            ptr::null_mut(),
            ptr::null_mut(),
            (*cdata).session(),
            (*cdata).cwd,
            JobCallbacks {
                complete: Some(Box::new(move |job, io| cmd_run_shell_callback(job, cdata, io))),
                on_release: Some(Box::new(move || cmd_run_shell_free(cdata))),
                ..JobCallbacks::default()
            },
            (*cdata).flags,
            -1 as i32,
            -1 as i32,
        )
        .is_null()
        {
            if (*cdata)
                .item
                .is_null()
            {
                status_message_set(c, -1 as i32, 1 as i32, 0 as i32, 0 as i32, |message| {
                    message.bytes(b"failed to run command: ");
                    message.bytes(command);
                });
            } else {
                cmdq_error_fmt((*cdata).item, |message| {
                    message.bytes(b"failed to run command: ");
                    message.bytes(command);
                });
                cmdq_continue((*cdata).item);
            }
            cmd_run_shell_free(cdata);
        }
        return;
    }
    cmdlist = args_make_commands((*cdata).state, 0 as i32, ptr::null_mut(), &raw mut error);
    if cmdlist.is_null() {
        if (*cdata)
            .item
            .is_null()
        {
            *error = toupper(*error as u8 as i32) as ::core::ffi::c_char;
            status_message_set(c, -1 as i32, 1 as i32, 0 as i32, 0 as i32, |message| message.c_str(error));
        } else {
            cmdq_error_fmt((*cdata).item, |message| message.c_str(error));
        }
        free(error as *mut ::core::ffi::c_void);
    } else if item.is_null() {
        new_item = cmdq_get_command(cmdlist, ptr::null_mut());
        cmdq_append(c, new_item);
        cmd_list_free(cmdlist);
    } else {
        new_item = cmdq_get_command(cmdlist, cmdq_get_state(item));
        cmdq_insert_after(item, new_item);
        cmd_list_free(cmdlist);
    }
    if !(*cdata)
        .item
        .is_null()
    {
        cmdq_continue((*cdata).item);
    }
    cmd_run_shell_free(cdata);
}
unsafe fn cmd_run_shell_callback(
    mut job: *mut job,
    cdata: *mut cmd_run_shell_data,
    _io: &mut crate::app::driver::IoContext<'_>,
) {
    let mut item: *mut cmdq_item = (*cdata).item;
    let command = (*cdata)
        .cmd
        .as_deref()
        .expect("a completed shell job has a command");
    let mut retcode: i32 = 0;
    let mut status: i32 = 0;
    let output = job_take_output(job);
    // Upstream: evbuffer_readline per line, then the unterminated tail only
    // when it is non-empty. Empty output prints nothing.
    let mut lines = output
        .split(|byte| *byte == b'\n')
        .peekable();
    while let Some(line) = lines.next() {
        if line.is_empty()
            && lines
                .peek()
                .is_none()
        {
            break;
        }
        cmd_run_shell_print(cdata, line);
    }
    status = job_get_status(job);
    if status & 0x7f as i32 == 0 as i32 {
        retcode = (status & 0xff00 as i32) >> 8 as i32;
        if retcode != 0 as i32 {
            let mut message = Vec::new();
            message.extend_from_slice(b"'");
            message.extend_from_slice(command);
            message.extend_from_slice(b"' returned ");
            message.extend_from_slice(
                retcode
                    .to_string()
                    .as_bytes(),
            );
            cmd_run_shell_print(cdata, &message);
        }
    } else if ((status & 0x7f as i32) + 1 as i32) as i8 as i32 >> 1 as i32 > 0 as i32 {
        retcode = status & 0x7f as i32;
        let mut message = Vec::new();
        message.extend_from_slice(b"'");
        message.extend_from_slice(command);
        message.extend_from_slice(b"' terminated by signal ");
        message.extend_from_slice(
            retcode
                .to_string()
                .as_bytes(),
        );
        cmd_run_shell_print(cdata, &message);
        retcode += 128 as i32;
    } else {
        retcode = 0 as i32;
    }
    if !item.is_null() {
        if !cmdq_get_client(item).is_null()
            && (*cmdq_get_client(item))
                .session
                .is_null()
        {
            (*cmdq_get_client(item)).retval = retcode;
        }
        cmdq_continue(item);
    }
}
unsafe fn cmd_run_shell_free(cdata: *mut cmd_run_shell_data) {
    let core = (*cdata).core;
    let key = (*cdata)
        .key
        .expect("registered run-shell has no model key");
    core.remove_deadline_owner(DeadlineOwner::RunShell(key));
    let session = (*cdata).session();
    if !session.is_null() {
        session_remove_ref(session, b"cmd_run_shell_free\0".as_ptr() as *const ::core::ffi::c_char);
    }
    if !(*cdata)
        .client
        .is_null()
    {
        server_client_unref((*cdata).client);
    }
    if !(*cdata)
        .state
        .is_null()
    {
        args_make_commands_free((*cdata).state);
    }
    free(
        (*cdata)
            .cwd
            .cast(),
    );
    let owner = core
        .with_registry(|registry| registry.remove_run_shell(key))
        .expect("run-shell registry entry disappeared before final free");
    assert_eq!(owner.as_ref() as *const cmd_run_shell_data, cdata as *const cmd_run_shell_data);
    drop(owner);
}
