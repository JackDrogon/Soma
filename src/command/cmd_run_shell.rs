use crate::app::core::CoreHandle;
use crate::app::driver::IoContext;
pub use crate::app::server_client::Client;
use crate::app::server_client::{server_client_get_cwd, server_client_unref};
pub use crate::command::cmd_find::FindState;
use crate::command::cmd_find::cmd_find_from_nothing;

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
use crate::command::cmd::cmd_get_args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::{QueueItemId, cmdq_get_command};
pub use crate::format::FormatTree;
use crate::mux::PaneId;
use crate::mux::model::RunShellKey;
pub use crate::mux::session::Session;
use crate::mux::session::{session_add_ref, session_remove_ref};
use crate::mux::window::Pane;
use crate::mux::window::{window_pane_find_by_id, window_pane_set_mode};
use crate::ui::status::status_message_set;
use crate::ui::window_copy::{window_copy_add, window_view_mode};

use crate::process::job::{JobCallbacks, job_run};
use crate::runtime::deadline::{DeadlineDispatchOrder, DeadlineKind, DeadlineOwner, DueDeadline};
use crate::runtime::identity::JobId;

pub use crate::command::arguments::PreparedCommandState;

pub use crate::command::arguments::{ArgumentParseKind, ArgumentParseSpec};
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

pub struct RunShellState {
    pub(crate) core: CoreHandle,
    pub(crate) key: Option<RunShellKey>,
    pub(crate) deadline_order: DeadlineDispatchOrder,
    pub client: *mut Client,
    pub cmd: Option<BString>,
    pub state: *mut PreparedCommandState,
    pub cwd: *mut ::core::ffi::c_char,
    pub item: Option<QueueItemId>,
    target: FindState,
    pub wp_id: i32,
    pub flags: i32,
}

impl RunShellState {
    fn session(&self) -> *mut Session {
        self.target
            .session()
    }

    fn set_session(&mut self, session: Option<&Session>) {
        self.target
            .set_session(session);
    }
}
pub const JOB_NOWAIT: i32 = 0x1 as i32;
pub const JOB_SHOWSTDERR: i32 = 0x10 as i32;
use crate::command::cmd::CmdEntryFlags;
pub static cmd_run_shell_entry: CommandEntry = CommandEntry {
    name: c"run-shell",
    alias: Some(c"run"),
    args: ArgumentParseSpec {
        template: c"bd:Ct:Es:c:",
        lower: 0,
        upper: -1,
        cb: Some(cmd_run_shell_args_parse),
    },
    usage: c"[-bCE] [-c start-directory] [-d delay] [-t target-pane] [shell-command [argument ...]]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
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
) -> ArgumentParseKind {
    if (&*args).flag_count(b'C') != 0 {
        return ArgumentParseKind::ARGS_PARSE_COMMANDS_OR_STRING;
    }
    return ArgumentParseKind::ARGS_PARSE_STRING;
}
unsafe fn cmd_run_shell_print(cdata: *mut RunShellState, message: &[u8]) {
    let message = c_string_bytes(message);
    let mut wp: *mut Pane = ptr::null_mut();
    let mut fallback = FindState::default();
    if (*cdata).wp_id != -1 as i32 {
        wp = window_pane_find_by_id(
            (*cdata)
                .core
                .state(),
            PaneId::new((*cdata).wp_id as u32),
        );
    }
    if wp.is_null() {
        if let Some(item) = (*cdata).item {
            (*cdata)
                .core
                .state()
                .queue_item(item)
                .print_data(message);
            return;
        }
        if !(*cdata)
            .client
            .is_null()
        {
            let client = &*(*cdata).client;
            if !client
                .session()
                .is_null()
            {
                let session = &*client.session();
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
    let view_mode_active = match (*wp).current_mode_descriptor() {
        Some(descriptor) => ptr::eq(descriptor, &window_view_mode),
        None => false,
    };
    if !view_mode_active {
        window_pane_set_mode(
            wp,
            ptr::null_mut(),
            &raw const window_view_mode,
            None,
            ptr::null_mut(),
            ptr::null_mut(),
        );
    }
    window_copy_add(wp, 1 as i32, |line| line.bytes(message));
}
unsafe fn cmd_run_shell_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    let command_ptr = (command as *const Command).cast_mut();
    let args: *mut Args = cmd_get_args(command_ptr);
    let arguments = &*args;
    let target = ctx.target();
    let mut c: *mut Client = ctx.client();
    let mut tc: *mut Client = ctx.target_client();
    let mut s: *mut Session = target.session();
    let mut wp: *mut Pane = target.pane();
    let mut d: f64 = 0.;
    let mut end: *mut ::core::ffi::c_char = ptr::null_mut();
    let wait: i32 = (arguments.flag_count(b'b') == 0) as i32;
    let delay = arguments.get(b'd');
    if let Some(delay) = delay {
        let delay_c = build_c_string_or_fatal(|output| output.bytes(delay));
        d = strtod(delay_c.as_ptr(), &raw mut end);
        if *end as i32 != '\0' as i32 {
            ctx.error_fmt(|message| {
                message.bytes(b"invalid delay time: ");
                message.bytes(delay);
            });
            return Err(CmdError);
        }
    } else if arguments.count() == 0 {
        return Ok(CmdFlow::Normal);
    }
    let core = ctx.core_handle();
    let deadline_order = core
        .allocate_deadline_order()
        .unwrap_or_else(|_| crate::fatalx!("run-shell deadline order exhausted"));
    let mut owner = Box::new(RunShellState {
        core,
        key: None,
        deadline_order,
        client: ptr::null_mut(),
        cmd: None,
        state: ptr::null_mut(),
        cwd: ptr::null_mut(),
        item: None,
        target: FindState::default(),
        wp_id: 0,
        flags: 0,
    });
    let cdata = owner.as_mut() as *mut RunShellState;
    if arguments.flag_count(b'C') == 0 {
        if let Some(command) = arguments.string(0) {
            let mut tree = FormatTree::from_target(core, ctx.item_id());
            for index in 1..arguments.count() {
                let key = index.to_string();
                let argument = arguments
                    .string(index)
                    .expect("argument index is in range");
                tree.add(key.as_bytes(), |value| value.bytes(argument));
            }
            (*cdata).cmd = Some(tree.expand(command));
        }
    } else {
        (*cdata).state =
            args_make_commands_prepare(core, command_ptr, ctx.item_id(), 0 as u32, ptr::null(), wait, 1 as i32);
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
        (*cdata).item = Some(ctx.item_id());
    } else {
        (*cdata).client = tc;
        (*cdata).flags |= JOB_NOWAIT;
    }
    if !(*cdata)
        .client
        .is_null()
    {
        let client = &mut *(*cdata).client;
        crate::app::server_client::server_client_add_ref(client);
    }
    if let Some(cwd) = arguments.get(b'c') {
        (*cdata).cwd = xmemdup(
            cwd.as_ptr()
                .cast(),
            cwd.len(),
        );
    } else {
        let cwd = server_client_get_cwd(c, s);
        let cwd = build_c_string_or_fatal(|output| output.bytes(&cwd));
        (*cdata).cwd = xstrdup(cwd.as_ptr());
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
        let total_microseconds =
            u64::try_from(total_microseconds).unwrap_or_else(|_| crate::fatalx!("run-shell delay too large"));
        Duration::from_micros(total_microseconds)
    };
    let key = core.with_registry(|registry| {
        let key = registry
            .try_insert_run_shell(owner)
            .unwrap_or_else(|_| crate::fatalx!("run-shell registry full"));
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
    .unwrap_or_else(|_| crate::fatalx!("out of memory"));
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
                .map(|owner| owner as *mut RunShellState)
        });
    if let Some(cdata) = cdata {
        cmd_run_shell_start(cdata, io);
    }
}

unsafe fn cmd_run_shell_start(mut cdata: *mut RunShellState, io: &mut crate::app::driver::IoContext<'_>) {
    let mut c: *mut Client = (*cdata).client;
    let command = (*cdata)
        .cmd
        .as_deref();
    let item = (*cdata).item;
    let core = (*cdata)
        .core
        .state();
    let mut error: *mut ::core::ffi::c_char = ptr::null_mut();
    if (*cdata)
        .state
        .is_null()
    {
        let Some(command) = command else {
            if let Some(item) = item {
                core.continue_item(item);
            }
            cmd_run_shell_free(cdata);
            return;
        };
        if job_run(
            io,
            build_c_string_or_fatal(|output| output.bytes(command)).as_ptr(),
            0 as i32,
            ptr::null_mut(),
            None,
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
        .is_none()
        {
            if item.is_none() {
                status_message_set(c, -1 as i32, 1 as i32, 0 as i32, 0 as i32, |message| {
                    message.bytes(b"failed to run command: ");
                    message.bytes(command);
                });
            } else {
                core.queue_item(item.expect("waiting run-shell has an item"))
                    .error_fmt(|message| {
                        message.bytes(b"failed to run command: ");
                        message.bytes(command);
                    });
                core.continue_item(item.expect("waiting run-shell has an item"));
            }
            cmd_run_shell_free(cdata);
        }
        return;
    }
    match args_make_commands((*cdata).state, 0, ptr::null_mut(), &raw mut error) {
        None => {
            if item.is_none() {
                *error = toupper(*error as u8 as i32) as ::core::ffi::c_char;
                status_message_set(c, -1, 1, 0, 0, |message| message.c_str(error));
            } else {
                core.queue_item(item.expect("waiting run-shell has an item"))
                    .error_fmt(|message| message.c_str(error));
            }
            free(error as *mut ::core::ffi::c_void);
        }
        Some(cmdlist) if item.is_none() => {
            let new_item = cmdq_get_command(cmdlist, None);
            core.append(c, new_item);
        }
        Some(cmdlist) => {
            let item = item.expect("waiting run-shell has an item");
            let new_item = cmdq_get_command(
                cmdlist,
                Some(
                    core.queue_item(item)
                        .state(),
                ),
            );
            core.insert_after(item, new_item);
        }
    }
    if let Some(item) = item {
        core.continue_item(item);
    }
    cmd_run_shell_free(cdata);
}
unsafe fn cmd_run_shell_callback(
    job: JobId,
    cdata: *mut RunShellState,
    io: &mut crate::app::driver::IoContext<'_>,
) {
    let item = (*cdata).item;
    let command = (*cdata)
        .cmd
        .as_deref()
        .expect("a completed shell job has a command");
    let mut retcode: i32 = 0;
    let mut status: i32 = 0;
    let output = io
        .jobs
        .take_output(job)
        .expect("a completing job is still registered");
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
    status = io
        .jobs
        .status(job)
        .expect("a completing job is still registered");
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
    if let Some(item) = item {
        let item_client = (*cdata)
            .core
            .state()
            .queue_item(item)
            .client();
        if !item_client.is_null()
            && (*item_client)
                .session()
                .is_null()
        {
            (*item_client).retval = retcode;
        }
        (*cdata)
            .core
            .state()
            .continue_item(item);
    }
}
unsafe fn cmd_run_shell_free(cdata: *mut RunShellState) {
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
    assert_eq!(owner.as_ref() as *const RunShellState, cdata as *const RunShellState);
    drop(owner);
}
