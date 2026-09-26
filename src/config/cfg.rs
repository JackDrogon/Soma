use std::ffi::{CStr, CString, OsStr};
use std::fs::File;
use std::os::unix::ffi::OsStrExt;
use std::ptr::NonNull;
use std::rc::Rc;

use nix::errno::Errno;

use crate::app::log::LogBytes;
use crate::app::server::clients as server_clients;
pub use crate::app::server_client::client;
use crate::command::cmd::{CmdFlow, CmdList, CmdResult};
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_parse::{ParseError, cmd_parse_from_buffer, cmd_parse_from_file, cmd_parse_input};
use crate::command::cmd_queue::cmdq_get_callback1;
use crate::command::cmd_queue::{
    QueueStateFlags, cmdq_add_format, cmdq_append, cmdq_continue, cmdq_copy_state, cmdq_free_state,
    cmdq_get_client, cmdq_get_command, cmdq_get_state, cmdq_insert_after, cmdq_new_state, cmdq_print_data,
};
use crate::control::control_notify_fmt;
use crate::mux::window::window_pane_set_mode;
use crate::platform::bytes::{ByteWriter, build_c_string_or_fatal};
use crate::platform::libc_bindings::strerror;
use crate::ui::prompt_history::prompt_load_history;
use crate::ui::window_copy::{window_copy_add, window_view_mode};

use crate::command::arguments::Args;
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::mux::session::session;
use crate::mux::session::sessions_first;
pub use crate::mux::window::window_mode_entry;
pub use crate::mux::window::window_pane;

pub use crate::platform::libc_bindings::ENOENT;
pub use crate::platform::libc_bindings::{u_int, uint64_t};
pub const CMD_PARSE_QUIET: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const CMD_PARSE_PARSEONLY: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const CLIENT_CONTROL: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
// Process-wide config state stays global, as in C, until B10 moves it into the
// server's state.
pub static mut cfg_client: *mut client = ::core::ptr::null_mut::<client>();
pub static mut cfg_finished: ::core::ffi::c_int = 0;
/// Config load errors waiting for somewhere to be shown.
///
/// This stays one process-wide collection, exactly as the `cfg_causes` array and
/// its `cfg_ncauses` counter were: causes are produced while the config runs and
/// consumed later by whichever client or session turns up first. The list now
/// owns its messages, so its length is the only count and dropping it releases
/// both the messages and the array.
static mut CFG_CAUSES: Vec<CString> = Vec::new();
static mut cfg_item: *mut cmdq_item = ::core::ptr::null_mut::<cmdq_item>();
pub static mut cfg_quiet: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub static mut cfg_files: *mut *mut ::core::ffi::c_char = ::core::ptr::null_mut::<*mut ::core::ffi::c_char>();
pub static mut cfg_nfiles: u_int = 0;

/// Why loading config commands failed. The reason itself was already queued with
/// [`cfg_add_cause`], where every config error waits to be shown.
#[derive(Debug)]
pub(crate) struct ConfigLoadFailed;

unsafe fn cfg_client_done(
    _item: *mut cmdq_item,
    _data: *mut ::core::ffi::c_void,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    if cfg_finished == 0 {
        return Ok(CmdFlow::Wait);
    }
    Ok(CmdFlow::Normal)
}
unsafe fn cfg_done(
    _item: *mut cmdq_item,
    _data: *mut ::core::ffi::c_void,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    if cfg_finished != 0 {
        return Ok(CmdFlow::Normal);
    }
    cfg_finished = 1 as ::core::ffi::c_int;
    cfg_show_causes(::core::ptr::null_mut::<session>());
    if !cfg_item.is_null() {
        cmdq_continue(cfg_item);
    }
    prompt_load_history();
    Ok(CmdFlow::Normal)
}

/// Loads the config files named at startup.
pub unsafe fn start_cfg() {
    // Config commands run in the global queue without a client. Only the first
    // client is held back so its own command runs after the config; this early
    // its queue is still empty, so the wait lands ahead of its command.
    let first_client = server_clients.tqh_first;
    cfg_client = first_client;
    if !first_client.is_null() {
        cfg_item = cmdq_get_callback1(c"cfg_client_done".as_ptr(), cfg_client_done, ::core::ptr::null_mut());
        cmdq_append(first_client, cfg_item);
    }

    let flags = if cfg_quiet != 0 { CMD_PARSE_QUIET } else { 0 };
    for index in 0..cfg_nfiles as usize {
        // A file that fails has queued its cause; the rest still load.
        let _ = load_cfg(CStr::from_ptr(*cfg_files.add(index)), first_client, flags);
    }

    cmdq_append(
        ::core::ptr::null_mut(),
        cmdq_get_callback1(c"cfg_done".as_ptr(), cfg_done, ::core::ptr::null_mut()),
    );
}

/// Loads one config file and queues its commands in the global queue.
///
/// Under `CMD_PARSE_QUIET` a missing file is not an error, which is how the
/// default config paths may be absent.
unsafe fn load_cfg(path: &CStr, client: *mut client, flags: ::core::ffi::c_int) -> Result<(), ConfigLoadFailed> {
    crate::log_debug!("loading {}", LogBytes(path.to_bytes()));
    let file = match File::open(OsStr::from_bytes(path.to_bytes())) {
        Ok(file) => file,
        Err(error) => {
            let errno = error
                .raw_os_error()
                .expect("opening a NUL-free path fails only with an OS error");
            if errno == ENOENT && flags & CMD_PARSE_QUIET != 0 {
                return Ok(());
            }
            // The `strerror` wording C printed, not `io::Error`'s own text.
            cfg_add_cause(|cause| {
                cause.bytes(path.to_bytes());
                cause.bytes(b": ");
                cause.c_str(strerror(errno));
            });
            return Err(ConfigLoadFailed);
        }
    };

    let mut input = config_parse_input(path, client, ::core::ptr::null_mut(), flags);
    let result = cmd_parse_from_file(file, &raw mut input);
    queue_config_commands(result, &input, ::core::ptr::null_mut(), ::core::ptr::null_mut()).map(|_queued| ())
}

/// Loads config text read on a client's behalf (`source-file`) and queues its
/// commands after `item`, or in the global queue without one.
///
/// Returns the last command queued, so the next file's commands can follow it;
/// `None` when nothing was queued.
pub(crate) unsafe fn load_cfg_from_buffer(
    contents: &[u8],
    path: &CStr,
    client: *mut client,
    item: *mut cmdq_item,
    current: *mut cmd_find_state,
    flags: ::core::ffi::c_int,
) -> Result<Option<NonNull<cmdq_item>>, ConfigLoadFailed> {
    crate::log_debug!("loading {}", LogBytes(path.to_bytes()));
    let mut input = config_parse_input(path, client, item, flags);
    let result = cmd_parse_from_buffer(contents, &raw mut input);
    queue_config_commands(result, &input, item, current)
}

/// Parser input for config text: its name for error locations and
/// `current_file`, lines counted from 1, and the client and item it runs for.
fn config_parse_input(
    path: &CStr,
    client: *mut client,
    item: *mut cmdq_item,
    flags: ::core::ffi::c_int,
) -> cmd_parse_input {
    cmd_parse_input {
        flags,
        file: path.as_ptr(),
        line: 1,
        item,
        c: client,
        fs: cmd_find_state::default(),
    }
}

/// Queues what a config parse produced; a parse error becomes a config cause.
///
/// The commands go after `item` with a copy of its state, or at the end of the
/// global queue with a fresh one, and see the config's name as `current_file`.
/// Only parsing, as `CMD_PARSE_PARSEONLY` asks, queues nothing.
unsafe fn queue_config_commands(
    result: Result<Rc<CmdList>, ParseError>,
    input: &cmd_parse_input,
    item: *mut cmdq_item,
    current: *mut cmd_find_state,
) -> Result<Option<NonNull<cmdq_item>>, ConfigLoadFailed> {
    let list = match result {
        Ok(list) => list,
        Err(error) => {
            cfg_add_cause(|cause| {
                cause.bytes(
                    error
                        .message()
                        .to_bytes(),
                )
            });
            return Err(ConfigLoadFailed);
        }
    };
    if input.flags & CMD_PARSE_PARSEONLY != 0 {
        return Ok(None);
    }

    let state = if item.is_null() {
        cmdq_new_state(::core::ptr::null_mut(), ::core::ptr::null_mut(), QueueStateFlags::empty())
    } else {
        cmdq_copy_state(cmdq_get_state(item), current)
    };
    cmdq_add_format(state, c"current_file".as_ptr(), |value| value.c_str(input.file));
    let commands = cmdq_get_command(Rc::as_ptr(&list).cast_mut(), state);
    let last_queued = if item.is_null() {
        cmdq_append(::core::ptr::null_mut(), commands)
    } else {
        cmdq_insert_after(item, commands)
    };
    drop(list);
    cmdq_free_state(state);
    Ok(NonNull::new(last_queued))
}

/// Records one config load error to be shown later.
///
/// The whole message is assembled before it is stored, the way `xvasprintf`
/// produced it, and it ends at its first NUL because every sink below reads it
/// as a C string. A refused allocation is fatal for the same reason it was in C:
/// there is no partial cause worth keeping, and an abandoned one never enters
/// the list. Causes stay in the order they happened and are released only by the
/// code that shows them.
pub(crate) fn cfg_add_cause(build: impl FnOnce(&mut ByteWriter)) {
    // SAFETY: any unsafe append inside `build` is written, and justified, in the
    // caller's own unsafe context.
    let cause = unsafe { build_c_string_or_fatal(build) };

    // SAFETY: the list is only touched from the server thread, one call at a time.
    let causes = unsafe { &mut *(&raw mut CFG_CAUSES) };
    if causes
        .try_reserve(1)
        .is_err()
    {
        // `xreallocarray(cfg_causes, cfg_ncauses, sizeof *cfg_causes)` reported
        // nmemb * sizeof(char *), the requested total for the logical new cause
        // count, not the native element or the allocator reservation.
        crate::fatal!(
            Errno::ENOMEM,
            "xreallocarray: allocating {} bytes",
            // Wraps like C: the diagnostic is nmemb * sizeof, which wraps.
            size_of::<*mut ::core::ffi::c_char>().wrapping_mul(causes.len() + 1)
        );
    }
    causes.push(cause);
}

/// Sends one cause on a control client's own channel, where config errors have
/// their own notification rather than being printed as command output.
unsafe fn cfg_notify_cause(c: *mut client, cause: &CStr) {
    control_notify_fmt(c, |line| {
        line.bytes(b"%config-error ");
        line.bytes(cause.to_bytes());
    });
}

/// Hands every waiting cause to `item`'s client: as notifications for a
/// control client, otherwise as command output.
pub unsafe fn cfg_print_causes(mut item: *mut cmdq_item) {
    let c: *mut client = cmdq_get_client(item);
    let to_control = !c.is_null() && (*c).flags & CLIENT_CONTROL as uint64_t != 0;

    // Taking the list hands every message to this loop, so they are all released
    // once it ends whether or not a sink kept anything.
    for cause in ::core::mem::take(&mut *(&raw mut CFG_CAUSES)) {
        if to_control {
            cfg_notify_cause(c, &cause);
        } else {
            cmdq_print_data(item, cause.to_bytes());
        }
    }
}
/// Shows the waiting causes to the first client: as notifications for a
/// control client, otherwise in a view mode pane of an attached session.
pub unsafe fn cfg_show_causes(mut s: *mut session) {
    let c: *mut client = server_clients.tqh_first;
    if (*(&raw const CFG_CAUSES)).is_empty() {
        return;
    }

    if !c.is_null() && (*c).flags & CLIENT_CONTROL as uint64_t != 0 {
        for cause in ::core::mem::take(&mut *(&raw mut CFG_CAUSES)) {
            cfg_notify_cause(c, &cause);
        }
        return;
    }

    // Without a control client the causes go into a view mode pane, which needs
    // a session someone is actually looking at. Until one turns up nothing is
    // shown and nothing is discarded, so a later attach still sees them.
    if s.is_null() {
        if !c.is_null()
            && !(*c)
                .session
                .is_null()
        {
            s = (*c).session;
        } else {
            s = sessions_first();
        }
    }
    if s.is_null() || (*s).attached == 0 as u_int {
        return;
    }

    let wp: *mut window_pane = (*(*(*s).curw).window).active;
    let wme: *mut window_mode_entry = (*wp)
        .modes
        .tqh_first;
    if wme.is_null() || (*wme).mode != &raw const window_view_mode {
        window_pane_set_mode(
            wp,
            ::core::ptr::null_mut::<window_pane>(),
            &raw const window_view_mode,
            ::core::ptr::null_mut::<cmdq_item>(),
            ::core::ptr::null_mut::<cmd_find_state>(),
            ::core::ptr::null_mut::<Args>(),
        );
    }
    for cause in ::core::mem::take(&mut *(&raw mut CFG_CAUSES)) {
        window_copy_add(wp, 0 as ::core::ffi::c_int, |line| line.bytes(cause.to_bytes()));
    }
}

#[cfg(test)]
mod tests {
    //! What the config error list keeps, in what order, and when it lets go.
    //!
    //! The list is process-wide state, exactly as `cfg_causes`/`cfg_ncauses` were,
    //! so the in-process cases take [`CAUSES_LOCK`] and start from an empty list.
    //!
    //! Allocation failure ends the process, so those cases go through the shared
    //! [`crate::platform::alloc_failure_harness`] instead of being observed here.

    use std::path::{Path, PathBuf};
    use std::sync::{Mutex, MutexGuard};

    use super::*;
    use crate::app::log::{log_add_level, log_open};
    use crate::platform::alloc_failure_harness::{
        arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root, run_child,
    };

    static CAUSES_LOCK: Mutex<()> = Mutex::new(());

    /// Exclusive use of the list, starting empty. A poisoned lock would only hide
    /// the failure that poisoned it, so the guard is taken either way.
    fn empty_cause_list() -> MutexGuard<'static, ()> {
        let guard = CAUSES_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        unsafe { (*(&raw mut CFG_CAUSES)).clear() };
        guard
    }

    /// The stored causes as the bytes a sink would read.
    fn stored_causes() -> Vec<Vec<u8>> {
        unsafe { &*(&raw const CFG_CAUSES) }
            .iter()
            .map(|cause| {
                cause
                    .to_bytes()
                    .to_vec()
            })
            .collect()
    }

    /// A private directory for one case's config files.
    fn scratch_directory(case: &str) -> PathBuf {
        let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("_ref/tmp")
            .join(format!("cfg-{case}-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("failed to create cfg scratch directory");
        directory
    }

    fn c_path(path: &Path) -> CString {
        CString::new(
            path.as_os_str()
                .as_bytes(),
        )
        .expect("scratch paths have no NUL")
    }

    /// Loads `path` only to parse it, so nothing reaches the command queue.
    fn parse_only(path: &CStr, flags: ::core::ffi::c_int) -> Result<(), ConfigLoadFailed> {
        unsafe { load_cfg(path, ::core::ptr::null_mut(), flags | CMD_PARSE_PARSEONLY) }
    }

    fn strerror_text(errno: ::core::ffi::c_int) -> Vec<u8> {
        unsafe { CStr::from_ptr(strerror(errno)) }
            .to_bytes()
            .to_vec()
    }

    /// `path: <strerror text>`, the cause C recorded for a file it could not use.
    fn open_failure_cause(path: &CStr, errno: ::core::ffi::c_int) -> Vec<u8> {
        let mut expected = path
            .to_bytes()
            .to_vec();
        expected.extend_from_slice(b": ");
        expected.extend_from_slice(&strerror_text(errno));
        expected
    }

    #[test]
    fn causes_keep_their_order_and_raw_bytes() {
        let _list = empty_cause_list();

        cfg_add_cause(|cause| cause.bytes(b"/etc/tmux.conf:1: unknown command"));
        cfg_add_cause(|cause| cause.bytes(b"second \xff\xfe"));
        cfg_add_cause(|cause| unsafe { cause.c_str(c"third".as_ptr()) });

        assert_eq!(
            stored_causes(),
            vec![b"/etc/tmux.conf:1: unknown command".to_vec(), b"second \xff\xfe".to_vec(), b"third".to_vec(),],
        );
    }

    /// `xvasprintf` produced a C string and every sink below measured it with
    /// `strlen`, so a cause ends at its first NUL rather than carrying bytes no
    /// sink could read.
    #[test]
    fn a_cause_ends_at_its_first_nul() {
        let _list = empty_cause_list();

        cfg_add_cause(|cause| cause.bytes(b"visible\0hidden"));

        assert_eq!(stored_causes(), vec![b"visible".to_vec()]);
    }

    /// A config file that cannot be opened names itself and the `strerror`
    /// reason, and keeps the path's raw bytes even when they are not UTF-8.
    #[test]
    fn an_unreadable_config_file_reports_its_path_and_reason() {
        let _list = empty_cause_list();
        let path = c"/nonexistent-soma-cfg/\xff.conf";

        let loaded = parse_only(path, 0);

        assert!(loaded.is_err(), "a missing config file must report failure");
        assert_eq!(stored_causes(), vec![open_failure_cause(path, ENOENT)]);
    }

    /// Quiet loading skips a missing file, and only a missing one: any other
    /// reason the file cannot be opened is still reported.
    #[test]
    fn quiet_loading_skips_only_a_missing_file() {
        let _list = empty_cause_list();
        let directory = scratch_directory("quiet");
        let not_a_directory = directory.join("plain");
        std::fs::write(&not_a_directory, b"").expect("failed to write plain file");
        let beneath_a_file = c_path(&not_a_directory.join("tmux.conf"));

        assert!(parse_only(c"/nonexistent-soma-cfg/tmux.conf", CMD_PARSE_QUIET).is_ok());
        assert!(stored_causes().is_empty(), "a quiet missing file left a cause");

        assert!(parse_only(&beneath_a_file, CMD_PARSE_QUIET).is_err());
        assert_eq!(stored_causes(), vec![open_failure_cause(&beneath_a_file, Errno::ENOTDIR as i32)]);

        std::fs::remove_dir_all(&directory).expect("failed to clean cfg scratch directory");
    }

    /// A file is read as `getc` read it: a 0xff byte is data, not the end of
    /// input as it is in a buffer, so the quote closes and the stray brace on
    /// line 2 is the error.
    #[test]
    fn a_config_file_is_read_as_unsigned_bytes() {
        let _list = empty_cause_list();
        let directory = scratch_directory("bytes");
        let config = directory.join("high\u{e9}.conf");
        std::fs::write(&config, b"set -g @soma-cfg-test 'a\xffb'\r\n}\n").expect("failed to write config");
        let path = c_path(&config);

        assert!(parse_only(&path, 0).is_err());
        let mut expected = path
            .to_bytes()
            .to_vec();
        expected.extend_from_slice(b":2: syntax error");
        assert_eq!(stored_causes(), vec![expected]);

        std::fs::remove_dir_all(&directory).expect("failed to clean cfg scratch directory");
    }

    /// A directory opens but cannot be read. `getc` reported that as the end of
    /// input, so the directory loads as an empty config with no cause.
    #[test]
    fn an_unreadable_open_file_loads_as_empty() {
        let _list = empty_cause_list();
        let directory = scratch_directory("directory");
        assert_eq!(
            std::fs::read(&directory)
                .expect_err("reading a directory fails")
                .raw_os_error(),
            Some(Errno::EISDIR as i32)
        );

        assert!(parse_only(&c_path(&directory), 0).is_ok());
        assert!(stored_causes().is_empty(), "an unreadable file left a cause");

        std::fs::remove_dir_all(&directory).expect("failed to clean cfg scratch directory");
    }

    /// Printing consumes the whole list, so the same causes cannot be shown twice.
    #[test]
    fn printing_causes_releases_all_of_them() {
        let _list = empty_cause_list();
        cfg_add_cause(|cause| cause.bytes(b"first"));
        cfg_add_cause(|cause| cause.bytes(b"second"));

        // An unqueued item has no client, which is the branch that prints causes
        // as ordinary command output.
        unsafe {
            let item = cmdq_get_callback1(c"cfg-print-causes".as_ptr(), cfg_done, ::core::ptr::null_mut());
            cfg_print_causes(item);
            drop(Box::from_raw(item));
        }

        assert!(stored_causes().is_empty(), "printed causes were left in the list",);
    }

    /// With no client and no attached session there is nowhere to show a cause, so
    /// the list is kept for whoever attaches later.
    #[test]
    fn causes_survive_when_no_session_can_show_them() {
        let _list = empty_cause_list();
        assert!(unsafe { server_clients.tqh_first }.is_null(), "this case needs a server with no clients",);
        cfg_add_cause(|cause| cause.bytes(b"kept"));

        unsafe { cfg_show_causes(::core::ptr::null_mut::<session>()) };

        assert_eq!(stored_causes(), vec![b"kept".to_vec()]);
    }

    /// Bytes the child's cause carries. The length is odd and unusual so no
    /// unrelated allocation in the child matches the message reservation.
    const MESSAGE_SIZE: usize = 6151;

    const CHILD_ENV: &str = "SOMA_CFG_ALLOC_FAILURE_CHILD";
    const CHILD_TEST: &str = "config::cfg::tests::allocation_failure_child";
    const EXPAND_CHILD_TEST: &str = "config::cfg::tests::list_expand_allocation_failure_child";
    const LOG_PREFIX: &str = "tmux-cfg-allocation-";
    const PROCEEDED: &str = "proceeded";

    /// Bytes `xreallocarray` reported for a new `cfg_ncauses` of `char *` slots.
    /// This is the C diagnostic total, not the native `CString` element and not
    /// the allocator reservation the interposer actually refuses.
    fn cfg_causes_diagnostic_bytes(new_count: usize) -> usize {
        // Wraps like C: the diagnostic is nmemb * sizeof, which wraps.
        size_of::<*mut ::core::ffi::c_char>().wrapping_mul(new_count)
    }

    /// Bytes the interposer refuses to make the empty-list reservation fail. An
    /// empty `Vec` reserves a whole first block, so the size is measured rather
    /// than assumed.
    fn list_reserve_malloc_size() -> usize {
        let mut probe = Vec::<CString>::new();
        probe
            .try_reserve(1)
            .expect("probe reserve for the empty cause list");
        probe
            .capacity()
            .checked_mul(size_of::<CString>())
            .expect("cause list reserve size overflow")
    }

    /// Growing a full list: the allocator reservation, and the C diagnostic total
    /// for the logical new cause count.
    fn nonempty_list_growth() -> (usize, usize) {
        let mut probe = Vec::<CString>::new();
        probe
            .try_reserve(1)
            .expect("probe reserve for the first cause");
        probe.push(CString::new("0").expect("seed cause"));
        let fill_to = probe.capacity();
        while probe.len() < fill_to {
            probe
                .try_reserve(1)
                .expect("probe reserve while filling the first block");
            probe.push(
                CString::new(
                    probe
                        .len()
                        .to_string(),
                )
                .expect("fill cause"),
            );
        }
        let new_count = probe.len() + 1;
        probe
            .try_reserve(1)
            .expect("probe reserve for nonempty expansion");
        let malloc_size = probe
            .capacity()
            .checked_mul(size_of::<CString>())
            .expect("cause list growth size overflow");
        (malloc_size, cfg_causes_diagnostic_bytes(new_count))
    }

    #[test]
    fn message_allocation_failure_exits_like_fatal() {
        // `xvasprintf` is what the fixed C tmux reported for this same failure.
        prove_fatal("message", CHILD_TEST, MESSAGE_SIZE, "fatal: Cannot allocate memory: xvasprintf");
    }

    /// `try_build_c_string` copies the assembled bytes into a second, independent
    /// NUL-terminated buffer. Failing that reservation is a different allocation
    /// from the ByteWriter that built the message.
    #[test]
    fn nul_buffer_allocation_failure_exits_like_fatal() {
        prove_fatal("nul", CHILD_TEST, MESSAGE_SIZE + 1, "fatal: Cannot allocate memory: xvasprintf");
    }

    #[test]
    fn list_allocation_failure_exits_like_fatal() {
        let fail_size = list_reserve_malloc_size();
        let diagnostic = cfg_causes_diagnostic_bytes(1);
        assert_ne!(
            fail_size, diagnostic,
            "the interposer size is the allocator reservation, not the C diagnostic total",
        );
        prove_fatal(
            "list",
            CHILD_TEST,
            fail_size,
            &format!("fatal: Cannot allocate memory: xreallocarray: allocating {diagnostic} bytes"),
        );
    }

    #[test]
    fn nonempty_list_allocation_failure_exits_like_fatal() {
        let (fail_size, diagnostic) = nonempty_list_growth();
        assert_ne!(
            fail_size, diagnostic,
            "the interposer size is the allocator reservation, not the C diagnostic total",
        );
        assert_ne!(
            diagnostic,
            cfg_causes_diagnostic_bytes(1),
            "a nonempty expansion must not lock the empty-list diagnostic",
        );
        prove_fatal(
            "list-expand",
            EXPAND_CHILD_TEST,
            fail_size,
            &format!("fatal: Cannot allocate memory: xreallocarray: allocating {diagnostic} bytes"),
        );
    }

    /// Negative control: the same children and the same payloads with only the
    /// refused reservation removed. The cause is then stored, so the fatal exits
    /// above are attributable to the injected failure rather than to the payload
    /// or the harness.
    #[test]
    fn adding_a_cause_succeeds_without_the_injected_failure() {
        prove_proceeds("control", CHILD_TEST);
        prove_proceeds("list-expand-control", EXPAND_CHILD_TEST);
    }

    fn prove_fatal(case: &str, child_test: &str, fail_size: usize, expected_fatal: &str) {
        let run_root = new_run_root(case);
        let preload = compile_interposer(&run_root);

        let output = run_child(&run_root, CHILD_ENV, child_test, fail_size, Some(&preload));
        let log = child_log(&run_root, LOG_PREFIX);

        assert_eq!(
            output
                .status
                .code(),
            Some(1),
            "{case} refused allocation did not exit like fatal: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            !stderr.contains("memory allocation of"),
            "{case} aborted in the allocator instead of exiting like fatal:\n{stderr}",
        );
        assert_timestamped_fatal(&log, expected_fatal);
        assert!(
            !run_root
                .join(PROCEEDED)
                .exists(),
            "{case} stored a cause after a refused allocation",
        );

        std::fs::remove_dir_all(&run_root).expect("failed to clean cfg allocation failure directory");
    }

    fn prove_proceeds(case: &str, child_test: &str) {
        let run_root = new_run_root(case);

        let output = run_child(&run_root, CHILD_ENV, child_test, MESSAGE_SIZE, None);
        let log = child_log(&run_root, LOG_PREFIX);

        assert_eq!(
            output
                .status
                .code(),
            Some(0),
            "{case} control child did not finish normally: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        );
        assert!(
            !log.contains("fatal:"),
            "{case} control child reported a fatal without an injected failure:\n{log}",
        );
        assert!(
            run_root
                .join(PROCEEDED)
                .is_file(),
            "{case} control child never stored its cause",
        );

        std::fs::remove_dir_all(&run_root).expect("failed to clean cfg allocation control directory");
    }

    /// Gives the child somewhere to write, since `fatal` reports to the log file
    /// rather than to a standard stream.
    fn open_child_log() {
        unsafe {
            log_add_level();
            log_open(c"cfg-allocation".as_ptr());
        }
    }

    #[test]
    fn allocation_failure_child() {
        if std::env::var_os(CHILD_ENV).is_none() {
            return;
        }
        open_child_log();

        // The payload is built with spare capacity, before arming, so neither its
        // own buffer nor its length can be confused with the reservations under
        // test.
        let mut message = Vec::with_capacity(2 * MESSAGE_SIZE);
        message.resize(MESSAGE_SIZE, b'x');

        arm_interposer();
        cfg_add_cause(|cause| cause.bytes(&message));

        assert_eq!(stored_causes(), vec![message], "the cause did not reach the list",);
        std::fs::write(PROCEEDED, b"1").expect("failed to record cfg allocation progress");
    }

    #[test]
    fn list_expand_allocation_failure_child() {
        if std::env::var_os(CHILD_ENV).is_none() {
            return;
        }
        open_child_log();

        cfg_add_cause(|cause| cause.bytes(b"0"));
        let fill_to = unsafe { (*(&raw const CFG_CAUSES)).capacity() };
        while stored_causes().len() < fill_to {
            let label = stored_causes()
                .len()
                .to_string();
            cfg_add_cause(|cause| cause.bytes(label.as_bytes()));
        }

        arm_interposer();
        cfg_add_cause(|cause| cause.bytes(b"next"));

        assert_eq!(stored_causes().len(), fill_to + 1, "the new cause did not reach the list",);
        std::fs::write(PROCEEDED, b"1").expect("failed to record cfg allocation progress");
    }
}
