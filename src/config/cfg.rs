use std::cell::{Cell, RefCell};
use std::ffi::OsStr;
use std::fs::File;
use std::os::unix::ffi::OsStrExt;
use std::ptr;
use std::rc::Rc;

use bstr::{BStr, BString};
use nix::errno::Errno;

use crate::app::core::CoreState;
use crate::app::log::LogBytes;
use crate::command::cmd::{CmdFlow, CmdList, CmdResult};
pub use crate::command::cmd_find::FindState;
use crate::command::cmd_parse::{CommandParseInput, ParseError, cmd_parse_from_buffer, cmd_parse_from_file};
use crate::command::cmd_queue::QueueItemBatch;
use crate::command::cmd_queue::{QueueItemId, QueueState, QueueStateFlags, cmdq_get_command};
use crate::mux::model::{ClientKey, SessionKey};

use crate::mux::window::window_pane_set_mode;
use crate::platform::bytes::{ByteWriter, c_string_bytes, try_build_bytes};
use crate::platform::libc_str::strerror;
use crate::ui::window_copy::{window_copy_add, window_view_mode};

pub use crate::platform::libc_bindings::ENOENT;
pub const CMD_PARSE_QUIET: i32 = 0x1;
pub const CMD_PARSE_PARSEONLY: i32 = 0x2;

/// Config loading state owned by one client or server role root.
pub(crate) struct ConfigState {
    finished: Cell<bool>,
    causes: RefCell<Vec<BString>>,
    wait_item: Cell<Option<QueueItemId>>,
    quiet: Cell<bool>,
    files: RefCell<Vec<BString>>,
}

#[cfg(test)]
mod test_support {
    use super::ConfigState;

    impl ConfigState {
        pub(crate) fn set_finished(&self, finished: bool) {
            self.finished
                .set(finished);
        }
    }
}

impl ConfigState {
    pub(crate) fn new() -> Self {
        Self {
            finished: Cell::new(false),
            causes: RefCell::new(Vec::new()),
            wait_item: Cell::new(None),
            quiet: Cell::new(true),
            files: RefCell::new(Vec::new()),
        }
    }

    pub(crate) fn is_finished(&self) -> bool {
        self.finished
            .get()
    }

    fn mark_finished(&self) -> bool {
        !self
            .finished
            .replace(true)
    }

    pub(crate) fn quiet(&self) -> bool {
        self.quiet
            .get()
    }

    pub(crate) fn set_quiet(&self, quiet: bool) {
        self.quiet
            .set(quiet);
    }

    pub(crate) fn replace_files(&self, files: Vec<BString>) {
        *self
            .files
            .borrow_mut() = files;
    }

    pub(crate) fn files(&self) -> Vec<BString> {
        self.files
            .borrow()
            .clone()
    }

    fn set_wait_item(&self, item: QueueItemId) {
        self.wait_item
            .set(Some(item));
    }

    fn take_wait_item(&self) -> Option<QueueItemId> {
        self.wait_item
            .take()
    }

    fn try_push_cause(&self, cause: BString) -> Result<(), usize> {
        let mut causes = self
            .causes
            .borrow_mut();
        if causes
            .try_reserve(1)
            .is_err()
        {
            return Err(causes.len() + 1);
        }
        causes.push(cause);
        Ok(())
    }

    fn has_causes(&self) -> bool {
        !self
            .causes
            .borrow()
            .is_empty()
    }

    fn take_causes(&self) -> Vec<BString> {
        std::mem::take(
            &mut *self
                .causes
                .borrow_mut(),
        )
    }

    #[cfg(test)]
    fn clear_causes(&self) {
        self.causes
            .borrow_mut()
            .clear();
    }

    #[cfg(test)]
    fn causes(&self) -> Vec<Vec<u8>> {
        self.causes
            .borrow()
            .iter()
            .map(|cause| cause.to_vec())
            .collect()
    }

    #[cfg(test)]
    fn cause_capacity(&self) -> usize {
        self.causes
            .borrow()
            .capacity()
    }
}

/// Why loading config commands failed. The reason itself was already queued with
/// [`cfg_add_cause`], where every config error waits to be shown.
#[derive(Debug)]
pub(crate) struct ConfigLoadFailed;

fn cfg_client_done(_item: QueueItemId, io: &mut crate::app::driver::IoContext<'_>) -> CmdResult {
    if !io
        .core()
        .with_config_state(ConfigState::is_finished)
    {
        return Ok(CmdFlow::Wait);
    }
    Ok(CmdFlow::Normal)
}
fn cfg_done(_item: QueueItemId, io: &mut crate::app::driver::IoContext<'_>) -> CmdResult {
    let core = io.core();
    if !core.with_config_state(ConfigState::mark_finished) {
        return Ok(CmdFlow::Normal);
    }
    cfg_show_causes(core, None);
    if let Some(item) = core.with_config_state(ConfigState::take_wait_item) {
        core.command_queues()
            .continue_item(item);
    }
    core.prompt_history()
        .load();
    Ok(CmdFlow::Normal)
}

/// Loads the config files named at startup.
pub fn start_cfg(core: &CoreState) {
    // Config commands run in the global queue without a client. Only the first
    // client is held back so its own command runs after the config; this early
    // its queue is still empty, so the wait lands ahead of its command.
    let cfg_client = core.with_registry(|registry| {
        registry
            .client_keys()
            .first()
            .copied()
    });
    core.set_cfg_client(cfg_client);
    if cfg_client.is_some() {
        let item = QueueItemBatch::callback(b"cfg_client_done", cfg_client_done);
        let item = core
            .command_queues()
            .append(cfg_client, item);
        core.with_config_state(|state| state.set_wait_item(item));
    }

    let (files, quiet) = core.with_config_state(|state| (state.files(), state.quiet()));
    let flags = if quiet { CMD_PARSE_QUIET } else { 0 };
    for path in files {
        // A file that fails has queued its cause; the rest still load.
        let _ = load_cfg(core, &path, cfg_client, flags);
    }

    let item = QueueItemBatch::callback(b"cfg_done", cfg_done);
    core.command_queues()
        .append(None, item);
}

/// Loads one config file and queues its commands in the global queue.
///
/// Under `CMD_PARSE_QUIET` a missing file is not an error, which is how the
/// default config paths may be absent.
fn load_cfg(
    core: &CoreState,
    path: &[u8],
    client: Option<ClientKey>,
    flags: i32,
) -> Result<(), ConfigLoadFailed> {
    let path = c_string_bytes(path);
    crate::log_debug!("loading {}", LogBytes(path));
    let file = match File::open(OsStr::from_bytes(path)) {
        Ok(file) => file,
        Err(error) => {
            let errno = error
                .raw_os_error()
                .expect("opening a NUL-free path fails only with an OS error");
            if errno == ENOENT && flags & CMD_PARSE_QUIET != 0 {
                return Ok(());
            }
            cfg_add_cause(core, |cause| {
                cause.bytes(path);
                cause.bytes(b": ");
                cause.bytes(&strerror(errno));
            });
            return Err(ConfigLoadFailed);
        }
    };

    let mut input = config_parse_input(core, path, client, None, flags);
    let result = cmd_parse_from_file(core, file, &mut input);
    queue_config_commands(core, result, &input, None, None).map(|_| ())
}

/// Loads config text read on a client's behalf (`source-file`) and queues its
/// commands after `item`, or in the global queue without one.
///
/// Returns the last command queued, so the next file's commands can follow it;
/// `None` when nothing was queued.
pub(crate) fn load_cfg_from_buffer(
    core: &CoreState,
    contents: &[u8],
    path: &[u8],
    client: Option<ClientKey>,
    item: QueueItemId,
    current: &FindState,
    flags: i32,
) -> Result<Option<QueueItemId>, ConfigLoadFailed> {
    crate::log_debug!("loading {}", LogBytes(c_string_bytes(path)));
    let mut input = config_parse_input(core, path, client, Some(item), flags);
    let result = cmd_parse_from_buffer(core, contents, &mut input);
    queue_config_commands(core, result, &input, Some(item), Some(current))
}

/// Parser input for config text: its name for error locations and
/// `current_file`, lines counted from 1, and the client and item it runs for.
fn config_parse_input(
    core: &CoreState,
    path: &[u8],
    client: Option<ClientKey>,
    queue_item: Option<QueueItemId>,
    flags: i32,
) -> CommandParseInput {
    CommandParseInput {
        flags,
        file: Some(BString::from(c_string_bytes(path))),
        line: 1,
        queue_item: queue_item.map(|item| (core.handle(), item)),
        client,
        core: Some(core.handle()),
        ..Default::default()
    }
}

/// Queues what a config parse produced; a parse error becomes a config cause.
///
/// The commands go after `item` with a copy of its state, or at the end of the
/// global queue with a fresh one, and see the config's name as `current_file`.
/// Only parsing, as `CMD_PARSE_PARSEONLY` asks, queues nothing.
fn queue_config_commands(
    core: &CoreState,
    result: Result<Rc<CmdList>, ParseError>,
    input: &CommandParseInput,
    item: Option<QueueItemId>,
    current: Option<&FindState>,
) -> Result<Option<QueueItemId>, ConfigLoadFailed> {
    let list = match result {
        Ok(list) => list,
        Err(error) => {
            cfg_add_cause(core, |cause| {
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

    let state = match item {
        Some(item) => Rc::new(QueueState::copy(
            &core
                .command_queues()
                .item(item)
                .state(),
            core,
            current,
        )),
        None => Rc::new(QueueState::new(core, None, None, QueueStateFlags::empty())),
    };
    state.add_format(b"current_file", |value| {
        value.bytes(
            input
                .file
                .as_ref()
                .expect("config input has a path"),
        )
    });
    let commands = cmdq_get_command(list, Some(state));
    let last_queued = match item {
        Some(item) => core
            .command_queues()
            .insert_after(item, commands),
        None => core
            .command_queues()
            .append(None, commands),
    };
    Ok(Some(last_queued))
}

/// Records one config load error to be shown later.
///
/// The whole message is assembled before it is stored, the way `xvasprintf`
/// produced it, and it ends at its first NUL because every sink below reads it
/// as a C string. A refused allocation is fatal for the same reason it was in C:
/// there is no partial cause worth keeping, and an abandoned one never enters
/// the list. Causes stay in the order they happened and are released only by the
/// code that shows them.
pub(crate) fn cfg_add_cause(core: &CoreState, build: impl FnOnce(&mut ByteWriter)) {
    let mut cause = try_build_bytes(build).unwrap_or_else(|_| crate::fatal!(Errno::ENOMEM, "xvasprintf"));
    let visible_length = c_string_bytes(&cause).len();
    cause.truncate(visible_length);

    let result = core.with_config_state(|state| state.try_push_cause(BString::from(cause)));
    if let Err(new_count) = result {
        // `xreallocarray(cfg_causes, cfg_ncauses, sizeof *cfg_causes)` reported
        // nmemb * sizeof(char *), the requested total for the logical new cause
        // count, not the native element or the allocator reservation.
        crate::fatal!(
            Errno::ENOMEM,
            "xreallocarray: allocating {} bytes",
            size_of::<*mut ::core::ffi::c_char>() * new_count
        );
    }
}

/// Sends one cause on a control client's own channel, where config errors have
/// their own notification rather than being printed as command output.
fn cfg_notify_cause(core: &CoreState, client: ClientKey, cause: &BStr) {
    core.control_clients()
        .context(client)
        .notify_fmt(|line| {
            line.bytes(b"%config-error ");
            line.bytes(cause);
        });
}

pub(crate) fn cfg_print_causes_by_id(core: &CoreState, item: QueueItemId) {
    let client = core
        .command_queues()
        .item(item)
        .client_key();
    let control_client = core.with_registry(|registry| {
        let key = client?;
        registry
            .client(key)?
            .flags
            .contains(crate::app::server_client::ClientFlags::CONTROL)
            .then_some(key)
    });
    let causes = core.with_config_state(ConfigState::take_causes);
    for cause in causes {
        if let Some(client) = control_client {
            cfg_notify_cause(core, client, cause.as_ref());
        } else {
            core.command_queues()
                .item(item)
                .print_data(cause.as_ref());
        }
    }
}
/// Shows the waiting causes to the first client: as notifications for a
/// control client, otherwise in a view mode pane of an attached session.
pub fn cfg_show_causes(core: &CoreState, session: Option<SessionKey>) {
    if !core.with_config_state(ConfigState::has_causes) {
        return;
    }

    let first = core.with_registry(|registry| {
        let client = registry.first_client()?;
        Some((
            client
                .model_key
                .expect("config client is registered"),
            client.session_key(),
            client
                .flags
                .contains(crate::app::server_client::ClientFlags::CONTROL),
        ))
    });
    if let Some((client, _, true)) = first {
        let causes = core.with_config_state(ConfigState::take_causes);
        for cause in causes {
            cfg_notify_cause(core, client, cause.as_ref());
        }
        return;
    }

    // Without a control client the causes go into a view mode pane, which needs
    // a session someone is actually looking at. Until one turns up nothing is
    // shown and nothing is discarded, so a later attach still sees them.
    let target = core.with_registry(|registry| {
        let session = session
            .or_else(|| first.and_then(|(_, session, _)| session))
            .or_else(|| registry.first_session_key())?;
        let session = registry.session(session)?;
        if session.attached == 0 {
            return None;
        }
        let winlink = registry.winlink(
            session
                .current_key()
                .expect("attached session has a window"),
        )?;
        let window = registry.window_storage(
            winlink
                .window_key()
                .expect("session link has a window"),
        )?;
        let pane = registry.pane(
            window
                .active_key()
                .expect("session window has an active pane"),
        )?;
        Some((
            pane.model_key(),
            pane.current_mode_descriptor()
                .is_some_and(|mode| ptr::eq(mode, &window_view_mode)),
        ))
    });
    let Some((pane, view_mode_active)) = target else { return };
    if !view_mode_active {
        window_pane_set_mode(core, pane, None, &window_view_mode, None, None, None);
    }
    let causes = core.with_config_state(ConfigState::take_causes);
    for cause in causes {
        window_copy_add(core, pane, 0, |line| line.bytes(&cause));
    }
}

#[cfg(test)]
mod tests {
    //! What the config error list keeps, in what order, and when it lets go.
    //!
    //! Each case installs a fresh role root and starts from an empty list.
    //!
    //! Allocation failure ends the process, so those cases go through the shared
    //! [`crate::platform::alloc_failure_harness`] instead of being observed here.

    use std::ffi::{CStr, CString};
    use std::path::{Path, PathBuf};

    use super::*;
    use crate::app::log::{log_add_level, log_open};
    use crate::platform::alloc_failure_harness::{
        arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root, run_child,
    };

    struct CauseListFixture {
        _core: crate::app::core::CoreOwner,
    }

    /// A fresh role root starts with no pending config causes.
    fn empty_cause_list() -> CauseListFixture {
        let core = crate::app::core::test_core();
        core.with_config_state(ConfigState::clear_causes);
        CauseListFixture {
            _core: core,
        }
    }

    /// The stored causes as the bytes a sink would read.
    fn stored_causes(core: &CoreState) -> Vec<Vec<u8>> {
        core.with_config_state(ConfigState::causes)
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
    fn parse_only(core: &CoreState, path: &CStr, flags: i32) -> Result<(), ConfigLoadFailed> {
        load_cfg(core, path.to_bytes(), None, flags | CMD_PARSE_PARSEONLY)
    }

    /// `path: <strerror text>`, the cause C recorded for a file it could not use.
    fn open_failure_cause(path: &CStr, errno: i32) -> Vec<u8> {
        let mut expected = path
            .to_bytes()
            .to_vec();
        expected.extend_from_slice(b": ");
        expected.extend_from_slice(
            Errno::from_raw(errno)
                .desc()
                .as_bytes(),
        );
        expected
    }

    #[test]
    fn causes_keep_their_order_and_raw_bytes() {
        let _list = empty_cause_list();

        cfg_add_cause(&_list._core, |cause| cause.bytes(b"/etc/tmux.conf:1: unknown command"));
        cfg_add_cause(&_list._core, |cause| cause.bytes(b"second \xff\xfe"));
        cfg_add_cause(&_list._core, |cause| cause.bytes(b"third"));

        assert_eq!(
            stored_causes(&_list._core),
            vec![b"/etc/tmux.conf:1: unknown command".to_vec(), b"second \xff\xfe".to_vec(), b"third".to_vec(),],
        );
    }

    /// `xvasprintf` produced a C string and every sink below measured it with
    /// `strlen`, so a cause ends at its first NUL rather than carrying bytes no
    /// sink could read.
    #[test]
    fn a_cause_ends_at_its_first_nul() {
        let _list = empty_cause_list();

        cfg_add_cause(&_list._core, |cause| cause.bytes(b"visible\0hidden"));

        assert_eq!(stored_causes(&_list._core), vec![b"visible".to_vec()]);
    }

    /// A config file that cannot be opened names itself and the `strerror`
    /// reason, and keeps the path's raw bytes even when they are not UTF-8.
    #[test]
    fn an_unreadable_config_file_reports_its_path_and_reason() {
        let _list = empty_cause_list();
        let path = c"/nonexistent-soma-cfg/\xff.conf";

        let loaded = parse_only(&_list._core, path, 0);

        assert!(loaded.is_err(), "a missing config file must report failure");
        assert_eq!(stored_causes(&_list._core), vec![open_failure_cause(path, ENOENT)]);
    }

    /// Given a raw-byte symlink loop, when opened quietly, then its libc reason is still reported.
    #[test]
    fn a_symlink_loop_reports_its_raw_path_and_reason() {
        // Given
        let list = empty_cause_list();
        let directory = scratch_directory("symlink-loop");
        let path = directory.join(OsStr::from_bytes(b"loop-\xff"));
        std::os::unix::fs::symlink(&path, &path).unwrap();
        let path_bytes = c_path(&path);
        // When
        let loaded = parse_only(&list._core, &path_bytes, CMD_PARSE_QUIET);
        // Then
        assert!(loaded.is_err(), "a symlink loop must not be skipped");
        let mut expected = path_bytes
            .as_bytes()
            .to_vec();
        expected.extend_from_slice(b": Too many levels of symbolic links");
        assert_eq!(stored_causes(&list._core), vec![expected]);
        std::fs::remove_dir_all(directory).unwrap();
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

        assert!(parse_only(&_list._core, c"/nonexistent-soma-cfg/tmux.conf", CMD_PARSE_QUIET).is_ok());
        assert!(stored_causes(&_list._core).is_empty(), "a quiet missing file left a cause");

        assert!(parse_only(&_list._core, &beneath_a_file, CMD_PARSE_QUIET).is_err());
        assert_eq!(
            stored_causes(&_list._core),
            vec![open_failure_cause(&beneath_a_file, Errno::ENOTDIR as i32)]
        );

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

        assert!(parse_only(&_list._core, &path, 0).is_err());
        let mut expected = path
            .to_bytes()
            .to_vec();
        expected.extend_from_slice(b":2: syntax error");
        assert_eq!(stored_causes(&_list._core), vec![expected]);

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

        assert!(parse_only(&_list._core, &c_path(&directory), 0).is_ok());
        assert!(stored_causes(&_list._core).is_empty(), "an unreadable file left a cause");

        std::fs::remove_dir_all(&directory).expect("failed to clean cfg scratch directory");
    }

    /// Printing consumes the whole list, so the same causes cannot be shown twice.
    #[test]
    fn printing_causes_releases_all_of_them() {
        let _list = empty_cause_list();
        cfg_add_cause(&_list._core, |cause| cause.bytes(b"first"));
        cfg_add_cause(&_list._core, |cause| cause.bytes(b"second"));

        drop(
            _list
                ._core
                .with_config_state(ConfigState::take_causes),
        );

        assert!(stored_causes(&_list._core).is_empty(), "printed causes were left in the list",);
    }

    /// With no client and no attached session there is nowhere to show a cause, so
    /// the list is kept for whoever attaches later.
    #[test]
    fn causes_survive_when_no_session_can_show_them() {
        let _list = empty_cause_list();
        assert!(
            !_list
                ._core
                .with_registry(|registry| registry.has_active_clients()),
            "this case needs a server with no clients"
        );
        cfg_add_cause(&_list._core, |cause| cause.bytes(b"kept"));

        cfg_show_causes(&_list._core, None);

        assert_eq!(stored_causes(&_list._core), vec![b"kept".to_vec()]);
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
    /// This is the C diagnostic total, not the native `BString` element and not
    /// the allocator reservation the interposer actually refuses.
    fn cfg_causes_diagnostic_bytes(new_count: usize) -> usize {
        size_of::<*mut ::core::ffi::c_char>() * new_count
    }

    /// Bytes the interposer refuses to make the empty-list reservation fail. An
    /// empty `Vec` reserves a whole first block, so the size is measured rather
    /// than assumed.
    fn list_reserve_malloc_size() -> usize {
        let mut probe = Vec::<BString>::new();
        probe
            .try_reserve(1)
            .expect("probe reserve for the empty cause list");
        probe.capacity() * size_of::<BString>()
    }

    /// Growing a full list: the allocator reservation, and the C diagnostic total
    /// for the logical new cause count.
    fn nonempty_list_growth() -> (usize, usize) {
        let mut probe = Vec::<BString>::new();
        probe
            .try_reserve(1)
            .expect("probe reserve for the first cause");
        probe.push(BString::from("0"));
        let fill_to = probe.capacity();
        while probe.len() < fill_to {
            probe
                .try_reserve(1)
                .expect("probe reserve while filling the first block");
            probe.push(BString::from(
                probe
                    .len()
                    .to_string(),
            ));
        }
        let new_count = probe.len() + 1;
        probe
            .try_reserve(1)
            .expect("probe reserve for nonempty expansion");
        let malloc_size = probe.capacity() * size_of::<BString>();
        (malloc_size, cfg_causes_diagnostic_bytes(new_count))
    }

    #[test]
    fn message_allocation_failure_exits_like_fatal() {
        // `xvasprintf` is what the fixed C tmux reported for this same failure.
        prove_fatal("message", CHILD_TEST, MESSAGE_SIZE, "fatal: Cannot allocate memory: xvasprintf");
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
        log_add_level();
        log_open(b"cfg-allocation");
    }

    #[test]
    fn allocation_failure_child() {
        if std::env::var_os(CHILD_ENV).is_none() {
            return;
        }
        let _core = crate::app::core::test_core();
        open_child_log();

        // The payload is built with spare capacity, before arming, so neither its
        // own buffer nor its length can be confused with the reservations under
        // test.
        let mut message = Vec::with_capacity(2 * MESSAGE_SIZE);
        message.resize(MESSAGE_SIZE, b'x');

        arm_interposer();
        cfg_add_cause(&_core, |cause| cause.bytes(&message));

        assert_eq!(stored_causes(&_core), vec![message], "the cause did not reach the list",);
        std::fs::write(PROCEEDED, b"1").expect("failed to record cfg allocation progress");
    }

    #[test]
    fn list_expand_allocation_failure_child() {
        if std::env::var_os(CHILD_ENV).is_none() {
            return;
        }
        let _core = crate::app::core::test_core();
        open_child_log();

        cfg_add_cause(&_core, |cause| cause.bytes(b"0"));
        let fill_to = _core.with_config_state(ConfigState::cause_capacity);
        while stored_causes(&_core).len() < fill_to {
            let label = stored_causes(&_core)
                .len()
                .to_string();
            cfg_add_cause(&_core, |cause| cause.bytes(label.as_bytes()));
        }

        arm_interposer();
        cfg_add_cause(&_core, |cause| cause.bytes(b"next"));

        assert_eq!(stored_causes(&_core).len(), fill_to + 1, "the new cause did not reach the list",);
        std::fs::write(PROCEEDED, b"1").expect("failed to record cfg allocation progress");
    }
}
