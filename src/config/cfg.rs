use std::cell::{Cell, RefCell};
use std::ffi::OsStr;
use std::fs::File;
use std::os::unix::ffi::OsStrExt;
use std::ptr;
use std::rc::Rc;

use bstr::{BStr, BString};
use std::io;

use crate::app::core::CoreState;
use crate::app::log::LogBytes;
use crate::command::cmd::{CmdFlow, CmdList, CmdResult};
pub use crate::command::cmd_find::FindState;
use crate::command::cmd_parse::CmdParseFlags;
use crate::command::cmd_parse::{CommandParseInput, cmd_parse_from_buffer, cmd_parse_from_file};
use crate::command::cmd_queue::QueueItemBatch;
use crate::command::cmd_queue::{QueueItemId, QueueState, QueueStateFlags, cmdq_get_command};
use crate::error::{ConfigError, Error, Message};
use crate::mux::model::{ClientKey, SessionKey};

use crate::platform::bytes::c_string_bytes;
use crate::ui::window_copy::{WINDOW_VIEW_MODE, window_copy_add};

/// Config loading state owned by one client or server role root.
pub(crate) struct ConfigState {
    finished: Cell<bool>,
    causes: RefCell<Vec<BString>>,
    wait_item: Cell<Option<QueueItemId>>,
    quiet: Cell<bool>,
    files: RefCell<Vec<BString>>,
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

    pub(crate) fn push_cause(&self, mut cause: Vec<u8>) {
        cause.truncate(c_string_bytes(&cause).len());
        self.causes
            .borrow_mut()
            .push(BString::from(cause));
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
}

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
    let mut flags = CmdParseFlags::empty();
    flags.set(CmdParseFlags::QUIET, quiet);
    for path in files {
        // A file that fails has queued its cause; the rest still load.
        let _ = load_cfg(core, &path, cfg_client, flags);
    }

    let item = QueueItemBatch::callback(b"cfg_done", cfg_done);
    core.command_queues()
        .append(None, item);
}

/// Loads a config file into the global queue; quiet mode skips only missing files.
fn load_cfg(
    core: &CoreState,
    path: &[u8],
    client: Option<ClientKey>,
    flags: CmdParseFlags,
) -> crate::error::Result<()> {
    let path = c_string_bytes(path);
    crate::log_debug!("loading {}", LogBytes(path));
    let file = match File::open(OsStr::from_bytes(path)) {
        Ok(file) => file,
        Err(error) => {
            if error.kind() == io::ErrorKind::NotFound && flags.contains(CmdParseFlags::QUIET) {
                return Ok(());
            }
            let error = Error::from(ConfigError::ConfigFileOpen {
                path: BString::from(path),
                source: error,
            });
            cfg_add_cause(core, &error);
            return Err(error);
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
    flags: CmdParseFlags,
) -> crate::error::Result<Option<QueueItemId>> {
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
    flags: CmdParseFlags,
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
/// Only parsing, as `CmdParseFlags::PARSE_ONLY` asks, queues nothing.
fn queue_config_commands(
    core: &CoreState,
    result: crate::error::Result<Rc<CmdList>>,
    input: &CommandParseInput,
    item: Option<QueueItemId>,
    current: Option<&FindState>,
) -> crate::error::Result<Option<QueueItemId>> {
    let list = match result {
        Ok(list) => list,
        Err(error) => {
            cfg_add_cause(core, &error);
            return Err(error);
        }
    };
    if !(input.flags & CmdParseFlags::PARSE_ONLY).is_empty() {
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
/// as a C string. Causes stay in the order they happened and are released only
/// by the code that shows them.
pub(crate) fn cfg_add_cause(core: &CoreState, error: &Error) {
    core.with_config_state(|state| state.push_cause(error.message()));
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
            .flags()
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
                .key()
                .expect("config client is registered"),
            client.session_key(),
            client
                .flags()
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
        if session.attached() == 0 {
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
                .is_some_and(|mode| ptr::eq(mode, &WINDOW_VIEW_MODE)),
        ))
    });
    let Some((pane, view_mode_active)) = target else { return };
    if !view_mode_active {
        core.modes()
            .set_pane(pane, None, &WINDOW_VIEW_MODE, None, None, None);
    }
    let causes = core.with_config_state(ConfigState::take_causes);
    for cause in causes {
        window_copy_add(core, pane, 0, |line| line.bytes(&cause));
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::{ConfigState, start_cfg};
    use crate::app::driver::IoContext;
    use crate::command::cmd_queue::cmdq_next;
    use crate::config::options::OptionDef;

    /// Finishes an empty startup through the same queued completion as the server.
    pub(crate) fn finish_loading(io: &mut IoContext<'_>) {
        let core = io.core();
        core.global_options()
            .borrow_mut()
            .set_default(core, OptionDef::find(b"history-file").unwrap());
        start_cfg(core);
        cmdq_next(None, io);
        if let Some(client) = core.cfg_client() {
            cmdq_next(Some(client), io);
        }
        assert!(core.with_config_state(ConfigState::is_finished), "config completion did not run");
    }
}

#[cfg(test)]
mod tests {
    //! What the config error list keeps, in what order, and when it lets go.
    //!
    //! Each case installs a fresh role root and starts from an empty list.
    use std::ffi::{CStr, CString};
    use std::path::{Path, PathBuf};

    use super::*;
    use crate::platform::bytes::{ByteWriter, build_bytes};

    fn record_cause(core: &CoreState, build: impl FnOnce(&mut ByteWriter)) {
        core.with_config_state(|state| state.push_cause(build_bytes(build)));
    }

    struct CauseListFixture {
        _core: crate::app::core::CoreOwner,
    }

    /// A fresh role root starts with no pending config causes.
    fn empty_cause_list() -> CauseListFixture {
        let core = crate::app::core::test_support::test_core();
        CauseListFixture {
            _core: core,
        }
    }

    /// The stored causes as the bytes a sink would read.
    fn stored_causes(core: &CoreState) -> Vec<Vec<u8>> {
        core.with_config_state(|state| {
            state
                .causes
                .borrow()
                .iter()
                .map(|cause| cause.to_vec())
                .collect()
        })
    }

    mod cause_growth {
        use super::*;

        /// Given many raw causes, when recorded, then growth preserves their order and NUL boundary.
        #[test]
        fn growth_keeps_complete_messages() {
            // Given
            let list = empty_cause_list();
            let mut expected = Vec::new();
            // When
            for number in 0..257 {
                record_cause(&list._core, |cause| {
                    write!(cause, "{number}:");
                    cause.bytes(b"\xff\0hidden");
                });
                let mut cause = format!("{number}:").into_bytes();
                cause.push(0xff);
                expected.push(cause);
            }
            // Then
            assert_eq!(stored_causes(&list._core), expected);
        }
    }

    mod parse_flags {
        use super::*;

        /// Given invalid config commands, when loaded, then causes retain each location in input order.
        #[test]
        fn failures_keep_source_order() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let item = crate::command::cmd_queue::test_support::completed_item();
            let cases: [(&[u8], &[u8]); 2] = [
                (b"missing-\xfe", b"first-\xff.conf:1: unknown command: missing-\xfe"),
                (b"list-c", b"second.conf:1: ambiguous command: list-c, could be: list-clients, list-commands"),
            ];
            // When
            for ((source, _), path) in cases
                .iter()
                .zip([b"first-\xff.conf\0ignored".as_slice(), b"second.conf"])
            {
                assert!(
                    load_cfg_from_buffer(
                        &core,
                        source,
                        path,
                        None,
                        item,
                        &FindState::default(),
                        CmdParseFlags::PARSE_ONLY,
                    )
                    .is_err()
                );
            }
            // Then
            assert_eq!(stored_causes(&core), cases.map(|(_, message)| message.to_vec()));
        }

        /// Given quiet parse-only input, when syntax fails, then quiet does not suppress the diagnostic.
        #[test]
        fn quiet_parse_only_still_reports_syntax_errors() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let item = crate::command::cmd_queue::test_support::completed_item();

            // When
            let result = load_cfg_from_buffer(
                &core,
                b"}",
                b"raw\xfe.conf",
                None,
                item,
                &FindState::default(),
                CmdParseFlags::QUIET | CmdParseFlags::PARSE_ONLY,
            );

            // Then
            assert!(result.is_err(), "quiet must not accept invalid syntax");
            assert_eq!(stored_causes(&core), [b"raw\xfe.conf:1: syntax error".to_vec()]);
        }

        /// Given verbose parse-only input, when loaded, then source lines print without queuing commands.
        #[test]
        fn verbose_parse_only_prints_each_source_line() {
            crate::app::driver::run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                crate::command::test_support::initialize_options(&owner);
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                let mut io = driver.io_context();
                let core = io.core();
                let client = crate::control::test_support::queued_client(core);
                core.with_registry_mut(|registry| {
                    registry
                        .client_mut(client)
                        .unwrap()
                        .apply_flags(
                            crate::app::server_client::ClientFlags::CONTROL,
                            crate::app::server_client::ClientFlags::empty(),
                        );
                });
                let item = core
                    .command_queues()
                    .append(
                        Some(client),
                        QueueItemBatch::callback(b"config-verbose", |_, _| Ok(CmdFlow::Normal)),
                    );

                // When
                let result = load_cfg_from_buffer(
                    core,
                    b"send-keys first\nsend-keys second",
                    b"verbose.conf",
                    Some(client),
                    item,
                    &FindState::default(),
                    CmdParseFlags::PARSE_ONLY | CmdParseFlags::VERBOSE,
                );

                // Then
                assert_eq!(result.unwrap(), None);
                assert_eq!(
                    crate::control::test_support::replies(core, client),
                    [b"verbose.conf:1: send-keys first".to_vec(), b"verbose.conf:2: send-keys second".to_vec()]
                );
                crate::command::cmd_queue::cmdq_next(Some(client), &mut io);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given parse-only config text, when loaded, then neither assignments nor commands are committed.
        #[test]
        fn parse_only_buffer_returns_no_queued_item() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let item = crate::command::cmd_queue::test_support::completed_item();
            // When
            let result = load_cfg_from_buffer(
                &core,
                b"PIN=value\nsend-keys hello",
                b"pin.conf",
                None,
                item,
                &FindState::default(),
                CmdParseFlags::PARSE_ONLY | CmdParseFlags::QUIET,
            );
            // Then
            assert_eq!(result.unwrap(), None);
            let environment = core
                .global_environment()
                .borrow();
            assert!(
                environment
                    .find(b"PIN")
                    .is_none()
            );
            assert!(stored_causes(&core).is_empty());
        }
    }

    mod startup_completion {
        use super::*;

        /// Given no startup files, when the config queue runs, then loading finishes before later callbacks.
        #[test]
        fn queued_completion_finishes_loading_before_followup() {
            crate::app::driver::run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                crate::command::test_support::initialize_options(&owner);
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                let mut io = driver.io_context();
                assert!(
                    !io.core()
                        .with_config_state(ConfigState::is_finished)
                );

                // When
                start_cfg(io.core());
                io.core()
                    .command_queues()
                    .append(
                        None,
                        QueueItemBatch::callback(b"after-config", |_, io| {
                            assert!(
                                io.core()
                                    .with_config_state(ConfigState::is_finished)
                            );
                            Ok(CmdFlow::Normal)
                        }),
                    );

                // Then
                assert_eq!(crate::command::cmd_queue::cmdq_next(None, &mut io), 2);
                assert!(
                    io.core()
                        .with_config_state(ConfigState::is_finished)
                );
                assert_eq!(crate::command::cmd_queue::cmdq_next(None, &mut io), 0);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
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
    fn parse_only(core: &CoreState, path: &CStr, flags: CmdParseFlags) -> crate::error::Result<()> {
        load_cfg(core, path.to_bytes(), None, flags | CmdParseFlags::PARSE_ONLY)
    }

    /// `path: <strerror text>`, the cause C recorded for a file it could not use.
    fn open_failure_cause(path: &CStr, reason: &[u8]) -> Vec<u8> {
        let mut expected = path
            .to_bytes()
            .to_vec();
        expected.extend_from_slice(b": ");
        expected.extend_from_slice(reason);
        expected
    }

    #[test]
    fn order_and_raw_bytes_preserved() {
        let _list = empty_cause_list();

        record_cause(&_list._core, |cause| cause.bytes(b"/etc/tmux.conf:1: unknown command"));
        record_cause(&_list._core, |cause| cause.bytes(b"second \xff\xfe"));
        record_cause(&_list._core, |cause| cause.bytes(b"third"));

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

        record_cause(&_list._core, |cause| cause.bytes(b"visible\0hidden"));

        assert_eq!(stored_causes(&_list._core), vec![b"visible".to_vec()]);
    }

    /// A config file that cannot be opened names itself and the `strerror`
    /// reason, and keeps the path's raw bytes even when they are not UTF-8.
    #[test]
    fn an_unreadable_config_file_reports_its_path_and_reason() {
        let _list = empty_cause_list();
        let path = c"/nonexistent-soma-cfg/\xff.conf";

        let loaded = parse_only(&_list._core, path, CmdParseFlags::empty());

        assert!(loaded.is_err(), "a missing config file must report failure");
        assert_eq!(stored_causes(&_list._core), vec![open_failure_cause(path, b"No such file or directory")]);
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
        let loaded = parse_only(&list._core, &path_bytes, CmdParseFlags::QUIET);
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

        assert!(parse_only(&_list._core, c"/nonexistent-soma-cfg/tmux.conf", CmdParseFlags::QUIET).is_ok());
        assert!(stored_causes(&_list._core).is_empty(), "a quiet missing file left a cause");

        assert!(parse_only(&_list._core, &beneath_a_file, CmdParseFlags::QUIET).is_err());
        assert_eq!(stored_causes(&_list._core), vec![open_failure_cause(&beneath_a_file, b"Not a directory")]);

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

        assert!(parse_only(&_list._core, &path, CmdParseFlags::empty()).is_err());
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
            Some(rustix::io::Errno::ISDIR.raw_os_error())
        );

        assert!(parse_only(&_list._core, &c_path(&directory), CmdParseFlags::empty()).is_ok());
        assert!(stored_causes(&_list._core).is_empty(), "an unreadable file left a cause");

        std::fs::remove_dir_all(&directory).expect("failed to clean cfg scratch directory");
    }

    /// Printing consumes the whole list, so the same causes cannot be shown twice.
    #[test]
    fn printing_causes_releases_all_of_them() {
        let _list = empty_cause_list();
        record_cause(&_list._core, |cause| cause.bytes(b"first"));
        record_cause(&_list._core, |cause| cause.bytes(b"second"));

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
    fn no_session_keeps_causes() {
        let _list = empty_cause_list();
        assert!(
            !_list
                ._core
                .with_registry(|registry| registry.has_active_clients()),
            "this case needs a server with no clients"
        );
        record_cause(&_list._core, |cause| cause.bytes(b"kept"));

        cfg_show_causes(&_list._core, None);

        assert_eq!(stored_causes(&_list._core), vec![b"kept".to_vec()]);
    }

    /// Given a long cause, when recorded, then the complete message reaches the list.
    #[test]
    fn long_causes_reach_the_list() {
        // Given
        let _core = crate::app::core::test_support::test_core();
        let message = vec![b'x'; 6151];
        // When
        record_cause(&_core, |cause| cause.bytes(&message));
        // Then
        assert_eq!(stored_causes(&_core), vec![message], "the cause did not reach the list",);
    }

    /// Given a full cause list, when another cause is recorded, then it grows without dropping a cause.
    #[test]
    fn full_list_grows() {
        // Given
        let _core = crate::app::core::test_support::test_core();

        record_cause(&_core, |cause| cause.bytes(b"0"));
        let fill_to = _core.with_config_state(|state| {
            state
                .causes
                .borrow()
                .capacity()
        });
        while stored_causes(&_core).len() < fill_to {
            let label = stored_causes(&_core)
                .len()
                .to_string();
            record_cause(&_core, |cause| cause.bytes(label.as_bytes()));
        }

        // When
        record_cause(&_core, |cause| cause.bytes(b"next"));
        // Then
        assert_eq!(stored_causes(&_core).len(), fill_to + 1, "the new cause did not reach the list",);
    }
}
