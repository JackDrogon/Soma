use std::ffi::{CStr, CString};

use crate::app::log::fatal;
use crate::app::server::clients as server_clients;
pub use crate::app::server_client::{client, key_event};
use crate::command::cmd::cmd_list_free;
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_parse::{
    cmd_parse_from_buffer, cmd_parse_from_file, cmd_parse_input, cmd_parse_result, cmd_parse_status,
};
use crate::command::cmd_queue::cmdq_get_callback1;
use crate::command::cmd_queue::{
    cmdq_add_format, cmdq_append, cmdq_copy_state, cmdq_free_state, cmdq_get_client,
    cmdq_get_command, cmdq_get_state, cmdq_insert_after, cmdq_new_state, cmdq_print_data,
};
use crate::control::control_notify_fmt;
use crate::mux::window::window_pane_set_mode;
use crate::platform::bytes::{ByteWriter, try_build_c_string};
use crate::platform::libc_bindings::{
    __errno_location, ENOMEM, fclose, fopen, free, memset, strerror,
};
use crate::ui::prompt_history::prompt_load_history;
use crate::ui::window_copy::{window_copy_add, window_view_mode};

pub use crate::command::arguments::args;
pub use crate::command::cmd::cmd_retval;
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::mux::session::session;
use crate::mux::session::sessions_first;
pub use crate::mux::window::window_mode_entry;
pub use crate::mux::window::{window, window_pane, winlink};

pub use crate::command::cmd_queue::cmdq_state;

unsafe extern "C" {
    unsafe fn cmdq_continue(_: *mut cmdq_item);
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
}
pub use crate::platform::libc_bindings::ENOENT;
pub use crate::platform::libc_bindings::{FILE, size_t, u_int, uint64_t};
pub const CMD_PARSE_QUIET: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const CMD_PARSE_PARSEONLY: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const CLIENT_CONTROL: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut cfg_client: *mut client = ::core::ptr::null_mut::<client>();
#[unsafe(no_mangle)]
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
#[unsafe(no_mangle)]
pub static mut cfg_quiet: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut cfg_files: *mut *mut ::core::ffi::c_char =
    ::core::ptr::null_mut::<*mut ::core::ffi::c_char>();
#[unsafe(no_mangle)]
pub static mut cfg_nfiles: u_int = 0;
unsafe extern "C" fn cfg_client_done(
    _item: *mut cmdq_item,
    _data: *mut ::core::ffi::c_void,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    if cfg_finished == 0 {
        return cmd_retval::CMD_RETURN_WAIT;
    }
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe extern "C" fn cfg_done(
    _item: *mut cmdq_item,
    _data: *mut ::core::ffi::c_void,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    if cfg_finished != 0 {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    cfg_finished = 1 as ::core::ffi::c_int;
    cfg_show_causes(::core::ptr::null_mut::<session>());
    if !cfg_item.is_null() {
        cmdq_continue(cfg_item);
    }
    prompt_load_history();
    return cmd_retval::CMD_RETURN_NORMAL;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn start_cfg() {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut i: u_int = 0;
    let mut flags: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    c = server_clients.tqh_first;
    cfg_client = c;
    if !c.is_null() {
        cfg_item = cmdq_get_callback1(
            b"cfg_client_done\0".as_ptr() as *const ::core::ffi::c_char,
            Some(
                cfg_client_done
                    as unsafe extern "C" fn(
                        *mut cmdq_item,
                        *mut ::core::ffi::c_void,
                        &mut crate::app::driver::IoContext<'_>,
                    ) -> cmd_retval,
            ),
            ::core::ptr::null_mut::<::core::ffi::c_void>(),
        );
        cmdq_append(c, cfg_item);
    }
    if cfg_quiet != 0 {
        flags = CMD_PARSE_QUIET;
    }
    i = 0 as u_int;
    while i < cfg_nfiles {
        load_cfg(
            *cfg_files.offset(i as isize),
            c,
            ::core::ptr::null_mut::<cmdq_item>(),
            ::core::ptr::null_mut::<cmd_find_state>(),
            flags,
            ::core::ptr::null_mut::<*mut cmdq_item>(),
        );
        i = i.wrapping_add(1);
    }
    cmdq_append(
        ::core::ptr::null_mut::<client>(),
        cmdq_get_callback1(
            b"cfg_done\0".as_ptr() as *const ::core::ffi::c_char,
            Some(
                cfg_done
                    as unsafe extern "C" fn(
                        *mut cmdq_item,
                        *mut ::core::ffi::c_void,
                        &mut crate::app::driver::IoContext<'_>,
                    ) -> cmd_retval,
            ),
            ::core::ptr::null_mut::<::core::ffi::c_void>(),
        ),
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn load_cfg(
    mut path: *const ::core::ffi::c_char,
    mut c: *mut client,
    mut item: *mut cmdq_item,
    mut current: *mut cmd_find_state,
    mut flags: ::core::ffi::c_int,
    mut new_item: *mut *mut cmdq_item,
) -> ::core::ffi::c_int {
    let mut f: *mut FILE = ::core::ptr::null_mut::<FILE>();
    let mut pi: cmd_parse_input = cmd_parse_input {
        flags: 0,
        file: ::core::ptr::null::<::core::ffi::c_char>(),
        line: 0,
        item: ::core::ptr::null_mut::<cmdq_item>(),
        c: ::core::ptr::null_mut::<client>(),
        fs: cmd_find_state {
            flags: 0,
            current: ::core::ptr::null_mut::<cmd_find_state>(),
            s: ::core::ptr::null_mut::<session>(),
            wl: ::core::ptr::null_mut::<winlink>(),
            w: ::core::ptr::null_mut::<window>(),
            wp: ::core::ptr::null_mut::<window_pane>(),
            idx: 0,
        },
    };
    let mut pr: *mut cmd_parse_result = ::core::ptr::null_mut::<cmd_parse_result>();
    let mut new_item0: *mut cmdq_item = ::core::ptr::null_mut::<cmdq_item>();
    let mut state: *mut cmdq_state = ::core::ptr::null_mut::<cmdq_state>();
    if !new_item.is_null() {
        *new_item = ::core::ptr::null_mut::<cmdq_item>();
    }
    log_debug(b"loading %s\0".as_ptr() as *const ::core::ffi::c_char, path);
    f = fopen(path, b"rb\0".as_ptr() as *const ::core::ffi::c_char);
    if f.is_null() {
        if *__errno_location() == ENOENT && flags & CMD_PARSE_QUIET != 0 {
            return 0 as ::core::ffi::c_int;
        }
        // `errno` is read before the message is built, so an allocation on the
        // way cannot overwrite the reason `fopen` left behind.
        let reason = strerror(*__errno_location());
        cfg_add_cause(|cause| {
            cause.c_str(path);
            cause.bytes(b": ");
            cause.c_str(reason);
        });
        return -1 as ::core::ffi::c_int;
    }
    memset(
        &raw mut pi as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        ::core::mem::size_of::<cmd_parse_input>(),
    );
    pi.flags = flags;
    pi.file = path;
    pi.line = 1 as u_int;
    pi.item = item;
    pi.c = c as *mut client;
    pr = cmd_parse_from_file(f, &raw mut pi);
    fclose(f);
    if (*pr).status.0 == cmd_parse_status::CMD_PARSE_ERROR.0 {
        cfg_add_cause(|cause| cause.c_str((*pr).error));
        free((*pr).error as *mut ::core::ffi::c_void);
        return -1 as ::core::ffi::c_int;
    }
    if flags & CMD_PARSE_PARSEONLY != 0 {
        cmd_list_free((*pr).cmdlist);
        return 0 as ::core::ffi::c_int;
    }
    if !item.is_null() {
        state = cmdq_copy_state(cmdq_get_state(item), current);
    } else {
        state = cmdq_new_state(
            ::core::ptr::null_mut::<cmd_find_state>(),
            ::core::ptr::null_mut::<key_event>(),
            0 as ::core::ffi::c_int,
        );
    }
    cmdq_add_format(state, c"current_file".as_ptr(), |value| {
        value.c_str(pi.file)
    });
    new_item0 = cmdq_get_command((*pr).cmdlist, state);
    if !item.is_null() {
        new_item0 = cmdq_insert_after(item, new_item0);
    } else {
        new_item0 = cmdq_append(::core::ptr::null_mut::<client>(), new_item0);
    }
    cmd_list_free((*pr).cmdlist);
    cmdq_free_state(state);
    if !new_item.is_null() {
        *new_item = new_item0;
    }
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn load_cfg_from_buffer(
    mut buf: *const ::core::ffi::c_void,
    mut len: size_t,
    mut path: *const ::core::ffi::c_char,
    mut c: *mut client,
    mut item: *mut cmdq_item,
    mut current: *mut cmd_find_state,
    mut flags: ::core::ffi::c_int,
    mut new_item: *mut *mut cmdq_item,
) -> ::core::ffi::c_int {
    let mut pi: cmd_parse_input = cmd_parse_input {
        flags: 0,
        file: ::core::ptr::null::<::core::ffi::c_char>(),
        line: 0,
        item: ::core::ptr::null_mut::<cmdq_item>(),
        c: ::core::ptr::null_mut::<client>(),
        fs: cmd_find_state {
            flags: 0,
            current: ::core::ptr::null_mut::<cmd_find_state>(),
            s: ::core::ptr::null_mut::<session>(),
            wl: ::core::ptr::null_mut::<winlink>(),
            w: ::core::ptr::null_mut::<window>(),
            wp: ::core::ptr::null_mut::<window_pane>(),
            idx: 0,
        },
    };
    let mut pr: *mut cmd_parse_result = ::core::ptr::null_mut::<cmd_parse_result>();
    let mut new_item0: *mut cmdq_item = ::core::ptr::null_mut::<cmdq_item>();
    let mut state: *mut cmdq_state = ::core::ptr::null_mut::<cmdq_state>();
    if !new_item.is_null() {
        *new_item = ::core::ptr::null_mut::<cmdq_item>();
    }
    log_debug(b"loading %s\0".as_ptr() as *const ::core::ffi::c_char, path);
    memset(
        &raw mut pi as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        ::core::mem::size_of::<cmd_parse_input>(),
    );
    pi.flags = flags;
    pi.file = path;
    pi.line = 1 as u_int;
    pi.item = item;
    pi.c = c as *mut client;
    pr = cmd_parse_from_buffer(buf, len, &raw mut pi);
    if (*pr).status.0 == cmd_parse_status::CMD_PARSE_ERROR.0 {
        cfg_add_cause(|cause| cause.c_str((*pr).error));
        free((*pr).error as *mut ::core::ffi::c_void);
        return -1 as ::core::ffi::c_int;
    }
    if flags & CMD_PARSE_PARSEONLY != 0 {
        cmd_list_free((*pr).cmdlist);
        return 0 as ::core::ffi::c_int;
    }
    if !item.is_null() {
        state = cmdq_copy_state(cmdq_get_state(item), current);
    } else {
        state = cmdq_new_state(
            ::core::ptr::null_mut::<cmd_find_state>(),
            ::core::ptr::null_mut::<key_event>(),
            0 as ::core::ffi::c_int,
        );
    }
    cmdq_add_format(state, c"current_file".as_ptr(), |value| {
        value.c_str(pi.file)
    });
    new_item0 = cmdq_get_command((*pr).cmdlist, state);
    if !item.is_null() {
        new_item0 = cmdq_insert_after(item, new_item0);
    } else {
        new_item0 = cmdq_append(::core::ptr::null_mut::<client>(), new_item0);
    }
    cmd_list_free((*pr).cmdlist);
    cmdq_free_state(state);
    if !new_item.is_null() {
        *new_item = new_item0;
    }
    return 0 as ::core::ffi::c_int;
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
    let message =
        try_build_c_string(build).unwrap_or_else(|_| unsafe { fatal(c"xvasprintf".as_ptr()) });
    let cause = CString::from_vec_with_nul(message)
        .expect("try_build_c_string ends the message at its first NUL");

    unsafe {
        let causes = &mut *(&raw mut CFG_CAUSES);
        if causes.try_reserve(1).is_err() {
            // `xreallocarray(cfg_causes, cfg_ncauses, sizeof *cfg_causes)`
            // reported nmemb * sizeof(char *), the requested total for the
            // logical new cause count, not the native element or the
            // allocator reservation.
            *__errno_location() = ENOMEM;
            fatal(
                c"xreallocarray: allocating %zu bytes".as_ptr(),
                size_of::<*mut ::core::ffi::c_char>().wrapping_mul(causes.len() + 1),
            );
        }
        causes.push(cause);
    }
}

/// Sends one cause on a control client's own channel, where config errors have
/// their own notification rather than being printed as command output.
unsafe fn cfg_notify_cause(c: *mut client, cause: &CStr) {
    control_notify_fmt(c, |line| {
        line.bytes(b"%config-error ");
        line.bytes(cause.to_bytes());
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn cfg_print_causes(mut item: *mut cmdq_item) {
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
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cfg_show_causes(mut s: *mut session) {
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
        if !c.is_null() && !(*c).session.is_null() {
            s = (*c).session;
        } else {
            s = sessions_first();
        }
    }
    if s.is_null() || (*s).attached == 0 as u_int {
        return;
    }

    let wp: *mut window_pane = (*(*(*s).curw).window).active;
    let wme: *mut window_mode_entry = (*wp).modes.tqh_first;
    if wme.is_null() || (*wme).mode != &raw const window_view_mode {
        window_pane_set_mode(
            wp,
            ::core::ptr::null_mut::<window_pane>(),
            &raw const window_view_mode,
            ::core::ptr::null_mut::<cmdq_item>(),
            ::core::ptr::null_mut::<cmd_find_state>(),
            ::core::ptr::null_mut::<args>(),
        );
    }
    for cause in ::core::mem::take(&mut *(&raw mut CFG_CAUSES)) {
        window_copy_add(wp, 0 as ::core::ffi::c_int, |line| {
            line.bytes(cause.to_bytes())
        });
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

    use std::sync::{Mutex, MutexGuard};

    use crate::app::log::{log_add_level, log_open};
    use crate::platform::alloc_failure_harness::{
        arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root,
        run_child,
    };

    use super::*;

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
            .map(|cause| cause.to_bytes().to_vec())
            .collect()
    }

    #[test]
    fn causes_keep_their_order_and_raw_bytes() {
        let _list = empty_cause_list();

        cfg_add_cause(|cause| cause.bytes(b"/etc/tmux.conf:1: unknown command"));
        cfg_add_cause(|cause| cause.bytes(b"second \xff\xfe"));
        cfg_add_cause(|cause| unsafe { cause.c_str(c"third".as_ptr()) });

        assert_eq!(
            stored_causes(),
            vec![
                b"/etc/tmux.conf:1: unknown command".to_vec(),
                b"second \xff\xfe".to_vec(),
                b"third".to_vec(),
            ],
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

    /// A config file that cannot be opened names itself and the reason, and keeps
    /// the path's raw bytes even when they are not UTF-8.
    #[test]
    fn an_unreadable_config_file_reports_its_path_and_reason() {
        let _list = empty_cause_list();
        let path = c"/nonexistent-soma-cfg/\xff.conf";

        let loaded = unsafe {
            load_cfg(
                path.as_ptr(),
                ::core::ptr::null_mut::<client>(),
                ::core::ptr::null_mut::<cmdq_item>(),
                ::core::ptr::null_mut::<cmd_find_state>(),
                0,
                ::core::ptr::null_mut::<*mut cmdq_item>(),
            )
        };

        assert_eq!(loaded, -1, "a missing config file must report failure");
        let mut expected = path.to_bytes().to_vec();
        expected.extend_from_slice(b": ");
        expected.extend_from_slice(unsafe { CStr::from_ptr(strerror(ENOENT)) }.to_bytes());
        assert_eq!(stored_causes(), vec![expected]);
    }

    /// Printing consumes the whole list, so the same causes cannot be shown twice.
    #[test]
    fn printing_causes_releases_all_of_them() {
        let _list = empty_cause_list();
        cfg_add_cause(|cause| cause.bytes(b"first"));
        cfg_add_cause(|cause| cause.bytes(b"second"));

        // A zeroed item has no client, which is the branch that prints causes as
        // ordinary command output.
        let mut item: cmdq_item = unsafe { ::core::mem::zeroed() };
        unsafe { cfg_print_causes(&raw mut item) };

        assert!(
            stored_causes().is_empty(),
            "printed causes were left in the list",
        );
    }

    /// With no client and no attached session there is nowhere to show a cause, so
    /// the list is kept for whoever attaches later.
    #[test]
    fn causes_survive_when_no_session_can_show_them() {
        let _list = empty_cause_list();
        assert!(
            unsafe { server_clients.tqh_first }.is_null(),
            "this case needs a server with no clients",
        );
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
            probe.push(CString::new(probe.len().to_string()).expect("fill cause"));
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
        prove_fatal(
            "message",
            CHILD_TEST,
            MESSAGE_SIZE,
            "fatal: Cannot allocate memory: xvasprintf",
        );
    }

    /// `try_build_c_string` copies the assembled bytes into a second, independent
    /// NUL-terminated buffer. Failing that reservation is a different allocation
    /// from the ByteWriter that built the message.
    #[test]
    fn nul_buffer_allocation_failure_exits_like_fatal() {
        prove_fatal(
            "nul",
            CHILD_TEST,
            MESSAGE_SIZE + 1,
            "fatal: Cannot allocate memory: xvasprintf",
        );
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
            output.status.code(),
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
            !run_root.join(PROCEEDED).exists(),
            "{case} stored a cause after a refused allocation",
        );

        std::fs::remove_dir_all(&run_root)
            .expect("failed to clean cfg allocation failure directory");
    }

    fn prove_proceeds(case: &str, child_test: &str) {
        let run_root = new_run_root(case);

        let output = run_child(&run_root, CHILD_ENV, child_test, MESSAGE_SIZE, None);
        let log = child_log(&run_root, LOG_PREFIX);

        assert_eq!(
            output.status.code(),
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
            run_root.join(PROCEEDED).is_file(),
            "{case} control child never stored its cause",
        );

        std::fs::remove_dir_all(&run_root)
            .expect("failed to clean cfg allocation control directory");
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

        assert_eq!(
            stored_causes(),
            vec![message],
            "the cause did not reach the list",
        );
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
            let label = stored_causes().len().to_string();
            cfg_add_cause(|cause| cause.bytes(label.as_bytes()));
        }

        arm_interposer();
        cfg_add_cause(|cause| cause.bytes(b"next"));

        assert_eq!(
            stored_causes().len(),
            fill_to + 1,
            "the new cause did not reach the list",
        );
        std::fs::write(PROCEEDED, b"1").expect("failed to record cfg allocation progress");
    }
}
