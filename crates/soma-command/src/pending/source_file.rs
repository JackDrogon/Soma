use std::cell::RefCell;

use bstr::BString;
use soma_client::client_view::ClientView;
use soma_format::expander::format_single_from_target;
use soma_kernel::client_flags::ClientFlags;
use soma_kernel::error::{ConfigError, Error, Result};
use soma_kernel::model_key::{ClientKey, ClientPin, SourceFileId, SourceFileKey};
use soma_kernel::queue_item::{QueueFlow, QueueItemId};
use soma_language::cmd_parse_flags::CmdParseFlags;
use soma_language::command::Command;
use soma_platform::bytes::built_bytes;
use soma_platform::glob::glob_matches;
use soma_platform::log::log_bytes::LogBytes;
use soma_slots::slot_map::SlotMap;
use soma_text::c_string::c_string_bytes;

use crate::command_borrow::CommandBorrow;
use crate::configuration::causes::cfg_print_causes_by_id;
use crate::queue::cmd_ctx::CmdCtx;
use crate::queue::executor::CmdResult;

/// Owned source-file operation spanning sequential file reads and the final queue callback.
/// Mirrors `struct cmd_source_file_data`; retains its client until completion or disposal.
/// `current` tracks the file being read, and `after` tracks the last inserted command to preserve file order.
pub struct SourceFileState {
    item: QueueItemId,
    client: Option<ClientKey>,
    _client_pin: Option<ClientPin>,
    flags: CmdParseFlags,
    after: QueueItemId,
    /// A file failed to load; the client's exit status reports it.
    failed: bool,
    current: usize,
    files: Vec<BString>,
}

/// Command-owned source completions, with no cross-repository effects during shutdown.
#[derive(Default)]
pub struct SourceFiles {
    states: RefCell<SlotMap<SourceFileId, SourceFileCompletion>>,
}

/// The read callback transfers its existing pin to explicit ownership at queue admission.
pub(crate) struct SourceFileCompletion {
    data: SourceFileState,
    pin: Option<ClientPin>,
}

impl SourceFiles {
    /// Transfers the read-phase pin to explicit completion ownership before enqueueing the token.
    pub fn insert(&self, mut data: SourceFileState) -> SourceFileKey {
        let pin = data
            ._client_pin
            .take();
        let id = self
            .states
            .borrow_mut()
            .insert(SourceFileCompletion {
                data,
                pin,
            });
        SourceFileKey::new(id)
    }

    /// Retires the key and returns its owner before any depth, output or client-release effects.
    pub(crate) fn take(&self, token: SourceFileKey) -> SourceFileCompletion {
        self.states
            .borrow_mut()
            .remove(token.into_inner())
            .expect("source-file continuation is registered")
    }

    /// Cancels only ownership, without leaving source depth or printing causes, as capture drop did.
    pub(crate) fn cancel(&self, command: CommandBorrow<'_>, token: SourceFileKey) {
        self.take(token)
            .release(command);
    }
}

/// Port of `cmd_source_file_complete_cb()`: releases one nesting level after sourced commands run.
/// Prints accumulated config causes before dropping the state and its retained client; resumes normal flow.
pub(crate) fn complete_continuation(command: CommandBorrow<'_>, item: QueueItemId, token: SourceFileKey) {
    let completion = command
        .source_files()
        .take(token);
    let data = completion.data();
    if let Some(key) = data.client() {
        let depth = command
            .clients()
            .with_clients_mut(|clients| {
                let client = clients
                    .client_mut(key)
                    .expect("source-file retains its client");
                client.leave_source_file()
            });
        soma_platform::log_debug!("cmd_source_file_complete_cb: depth now {depth}");
    } else {
        let depth = command
            .command_state()
            .finish_source_file();
        soma_platform::log_debug!("cmd_source_file_complete_cb: depth now {depth}");
    }
    cfg_print_causes_by_id(command, item);
    completion.release(command);
}

impl SourceFileCompletion {
    /// Borrows the completed read state before depth and client-release effects.
    pub(crate) fn data(&self) -> &SourceFileState {
        &self.data
    }

    /// Releases the client before file/state bytes, outside all repository borrows.
    pub(crate) fn release(self, command: CommandBorrow<'_>) {
        if let Some(client) = self.pin {
            ClientView::new(command.clients(), client.client()).release_pin(client);
        }
    }
}

impl SourceFileState {
    /// Starts a sequential read at its invoking item, before flags, paths or a client pin are acquired.
    pub fn new(item: QueueItemId, client: Option<ClientKey>, client_pin: Option<ClientPin>) -> Self {
        Self {
            item,
            client,
            _client_pin: client_pin,
            flags: CmdParseFlags::empty(),
            after: item,
            failed: false,
            current: 0,
            files: Vec::new(),
        }
    }

    /// Returns the invoking item used for errors and continuation.
    pub fn item(&self) -> QueueItemId {
        self.item
    }

    /// Returns the retained client's identity, or the clientless source scope.
    pub fn client(&self) -> Option<ClientKey> {
        self.client
    }

    /// Copies the parse policy selected at command admission.
    pub fn flags(&self) -> CmdParseFlags {
        self.flags
    }

    /// Lets the handler apply its quiet, parse-only and verbose options before reading.
    pub fn flags_mut(&mut self) -> &mut CmdParseFlags {
        &mut self.flags
    }

    /// Returns the insertion anchor that preserves sourced file order.
    pub fn after(&self) -> QueueItemId {
        self.after
    }

    /// Advances the insertion anchor after a sourced command batch is admitted.
    pub fn after_mut(&mut self) -> &mut QueueItemId {
        &mut self.after
    }

    /// Reports whether completion must fail an unattached client's exit status.
    pub fn failed(&self) -> bool {
        self.failed
    }

    /// Records path expansion or parsing failure for final completion.
    pub fn failed_mut(&mut self) -> &mut bool {
        &mut self.failed
    }

    /// Returns the index of the file whose read is completing.
    pub fn current(&self) -> usize {
        self.current
    }

    /// Advances to the next read after the current file's terminal event.
    pub fn current_mut(&mut self) -> &mut usize {
        &mut self.current
    }

    /// Borrows expanded paths in their sequential read order.
    pub fn files(&self) -> &Vec<BString> {
        &self.files
    }

    /// Initial config disposes the read owner without leaving depth or printing causes.
    pub fn release(mut self, command: CommandBorrow<'_>) {
        if let Some(pin) = self
            ._client_pin
            .take()
        {
            ClientView::new(command.clients(), pin.client()).release_pin(pin);
        }
    }

    /// Enters `cmd_source_file_exec()`'s nesting scope before taking its optional client pin.
    /// Reports whether that client uses control mode, which suppresses verbose source echoing.
    /// # Errors
    /// Reports and returns the nesting-limit error without incrementing depth or taking a pin.
    /// # Panics
    /// A supplied queue client must remain registered throughout admission.
    pub fn begin(&mut self, ctx: &CmdCtx<'_, '_>) -> Result<bool> {
        let command = ctx.command_borrow();
        let clients = command.clients();
        let Some(key) = self.client else {
            let depth = command
                .command_state()
                .begin_source_file(CMD_SOURCE_FILE_DEPTH_LIMIT);
            let Some(depth) = depth else {
                let error = Error::from(ConfigError::ConfigFileNestingLimit);
                ctx.report(&error);
                return Err(error);
            };
            soma_platform::log_debug!("cmd_source_file_exec: depth now {depth}");
            return Ok(false);
        };
        let depth = clients.with_clients_mut(|clients| {
            let client = clients
                .client_mut(key)
                .expect("queued client disappeared");
            if client.source_file_depth() >= CMD_SOURCE_FILE_DEPTH_LIMIT {
                return None;
            }
            Some((
                client.enter_source_file(),
                client
                    .flags()
                    .contains(ClientFlags::CONTROL),
            ))
        });
        let Some((depth, control)) = depth else {
            let error = Error::from(ConfigError::ConfigFileNestingLimit);
            ctx.report(&error);
            return Err(error);
        };
        soma_platform::log_debug!("cmd_source_file_exec: depth now {depth}");
        self._client_pin = Some(
            clients
                .with_clients_mut(|clients| clients.retain(key))
                .unwrap_or_else(|_| soma_platform::fatalx!("failed to pin client")),
        );
        Ok(control)
    }

    /// Collects `cmd_source_file_exec()`'s paths in argument/glob order without starting any reads.
    /// All arguments are attempted; quiet refusals leave prior status intact and the last reported error wins.
    /// # Errors
    /// Reports glob failures unless quiet and returns the last such failure after all path expansions.
    /// # Panics
    /// Every positional path must be text, as required by the command's parser specification.
    pub fn collect_paths(&mut self, command: &Command, ctx: &CmdCtx<'_, '_>, cwd: &[u8]) -> CmdResult {
        let arguments = command.args();
        let command_pack = ctx.command_borrow();
        let mut retval = Ok(QueueFlow::Normal);
        for index in 0..arguments.count() {
            let original_path = arguments
                .string(index)
                .expect("source-file paths must be text");
            let expanded;
            let path = if arguments.flag_count(b'F') != 0 {
                expanded = format_single_from_target(command_pack.formats(), ctx.item_id(), original_path);
                expanded.as_slice()
            } else {
                original_path.as_ref()
            };
            if path == b"-" {
                self.add_path(BString::from(b"-"));
                continue;
            }
            // Absolute paths are used as given; relative paths join the quoted cwd.
            // `%s` stopped at the first NUL before joining the relative path.
            let pattern = if path.first() == Some(&b'/') {
                built_bytes(|output| output.bytes(path))
            } else {
                let relative = c_string_bytes(path);
                built_bytes(|output| {
                    output.bytes(cwd);
                    output.bytes(b"/");
                    output.bytes(relative);
                })
            };
            soma_platform::log_debug!("cmd_source_file_exec: {}", LogBytes::new(&pattern));
            if let Err(error) = self.append_glob_matches(&pattern, path)
                && !self
                    .flags
                    .contains(CmdParseFlags::QUIET)
            {
                ctx.report(&error);
                retval = Err(error);
            }
        }
        retval
    }

    /// Port of `cmd_source_file_add()`: logs and appends one owned path in source execution order.
    fn add_path(&mut self, path: BString) {
        soma_platform::log_debug!("cmd_source_file_add: {}", LogBytes::new(&path));
        self.files
            .push(path);
    }

    /// Keeps source-file's existing printed errors without changing pending files on a failed expansion.
    pub(crate) fn append_glob_matches(&mut self, pattern: &[u8], path: &[u8]) -> Result<()> {
        let paths = glob_matches(pattern, path)?;
        for path in paths {
            self.add_path(path);
        }
        Ok(())
    }
}

/// Maximum active source-file nesting depth, checked before retaining another request.
pub const CMD_SOURCE_FILE_DEPTH_LIMIT: usize = 50;

#[cfg(test)]
mod tests {
    use soma_queue::continuation::Continuation;
    use soma_queue::queue_item_batch::QueueItemBatch;

    use super::*;
    use crate::queue::queues::{CommandQueues, cmdq_next};

    /// Given the nesting limit, when sourcing another file, then one refusal is reported before any read.
    #[test]
    fn nesting_limit_reported() {
        use std::rc::Rc;

        use soma_kernel::error::Message;
        use soma_language::command_id::CommandId;
        use soma_queue::queue_item_batch::cmdq_get_command;
        use soma_test_harness::local_runtime;

        use crate::queue::executor::{CmdResult, Executor};
        use crate::test_fixtures::{CommandFixture, mock};
        use crate::{parser, test_fixtures};

        /// `source-file` stands in with only its admission step, which owns the nesting rule.
        fn command(id: CommandId, command: &Command, context: &mut CmdCtx<'_, '_>) -> CmdResult {
            if id != CommandId::SourceFile {
                return mock::command(id, command, context);
            }
            let mut data = SourceFileState::new(context.item_id(), context.client_key(), None);
            data.begin(context)?;
            Ok(QueueFlow::Normal)
        }
        static EXECUTOR: Executor =
            Executor::new(command, mock::continuation, mock::file_event, mock::prompt_input);

        local_runtime::run_local(|| async {
            let owner = Rc::new(CommandFixture::with_executor(&EXECUTOR));
            let root = owner.shared_state();
            let core = root.as_ref();
            let command = core.command_borrow();
            test_fixtures::initialize_options(owner.mux_borrow());
            let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
            let mut io = driver.io_context();
            test_fixtures::finish_loading(core.command_borrow(), &mut io);
            for _ in 0..CMD_SOURCE_FILE_DEPTH_LIMIT {
                assert!(
                    command
                        .command_state()
                        .begin_source_file(CMD_SOURCE_FILE_DEPTH_LIMIT)
                        .is_some()
                );
            }
            let list = parser::entry::parse(command, b"source-file /unused.conf", None)
                .unwrap_or_else(|error| panic!("{:?}", error.message()));
            core.client_borrow()
                .admission()
                .append(None, cmdq_get_command(list, None));

            cmdq_next(command, None, &mut io);

            let messages = core
                .ui_borrow()
                .message_log()
                .newest_first();
            assert_eq!(messages.len(), 2);
            assert_eq!(messages[0].text, b"message: too many nested files");
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    /// Token execution leaves depth before release; cancellation only disposes ownership, as before.
    #[test]
    fn source_token_execution_and_cancellation_release_records_and_pins_at_their_boundaries() {
        use soma_test_harness::local_runtime;

        use crate::test_fixtures;
        use crate::test_fixtures::root::clients;
        local_runtime::run_local(|| async {
            let owner = test_fixtures::test_core();
            let core = owner.shared_state();
            let command = core.command_borrow();
            let clients = core.client_borrow();
            let client = clients::register_test_client(&core, b"source-owner");
            let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
            for execute in [false, true] {
                let anchor = clients
                    .admission()
                    .append(Some(client), test_fixtures::empty_command(core.client_borrow()));
                let pin = clients
                    .with_clients_mut(|clients| clients.retain(client))
                    .unwrap();
                clients.with_clients_mut(|clients| {
                    clients
                        .client_mut(client)
                        .unwrap()
                        .enter_source_file()
                });
                let data = SourceFileState::new(anchor, Some(client), None);
                let states = command.source_files();
                let id = states
                    .states
                    .borrow_mut()
                    .insert(SourceFileCompletion {
                        data,
                        pin: Some(pin),
                    });
                let token = SourceFileKey::new(id);
                let batch = QueueItemBatch::continuation(
                    b"cmd_source_file_complete_cb",
                    Continuation::SourceFileDone {
                        token,
                    },
                );
                assert_eq!(
                    states
                        .states
                        .borrow()
                        .keys()
                        .count(),
                    1
                );
                if execute {
                    clients
                        .admission()
                        .append(Some(client), batch);
                    assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 2);
                } else {
                    CommandQueues::new(command).discard_batch(batch);
                    assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 1);
                }
                assert_eq!(
                    states
                        .states
                        .borrow()
                        .keys()
                        .count(),
                    0
                );
                assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(1));
                let depth = clients.with_clients(|clients| {
                    clients
                        .client(client)
                        .unwrap()
                        .source_file_depth()
                });
                assert_eq!(depth, usize::from(!execute));
                if !execute {
                    clients.with_clients_mut(|clients| {
                        clients
                            .client_mut(client)
                            .unwrap()
                            .leave_source_file()
                    });
                }
            }
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    mod glob_paths {
        use std::os::unix::ffi::OsStrExt;

        use soma_kernel::error::Message;

        use super::*;
        use crate::test_fixtures::completed_item;

        /// Given files, hidden paths and raw names, when expanded, then glob sorts, unescapes and keeps bytes.
        #[test]
        fn ordered_matches_and_refusals() {
            use std::{ffi, fs, path, process};

            use soma_test_harness::child_test;
            // Given
            let root = child_test::repo_root()
                .join("_ref/tmp")
                .join(format!("source-glob-{}", process::id()));
            fs::create_dir_all(&root).expect("create isolated glob directory");
            struct Cleanup(path::PathBuf);
            impl Drop for Cleanup {
                fn drop(&mut self) {
                    fs::remove_dir_all(&self.0).expect("remove isolated glob directory");
                }
            }
            let _cleanup = Cleanup(root.clone());
            for name in [b"z.conf".as_slice(), b"a.conf", b"raw-\xff.conf", b".hidden.conf", b"literal*.txt"] {
                fs::write(root.join(ffi::OsStr::from_bytes(name)), b"").unwrap();
            }
            let item = completed_item();
            let mut state = SourceFileState::new(item, None, None);
            let pattern = |suffix: &[u8]| {
                built_bytes(|out| {
                    out.bytes(
                        root.as_os_str()
                            .as_bytes(),
                    );
                    out.bytes(b"/");
                    out.bytes(suffix);
                })
            };
            // When
            assert!(
                state
                    .append_glob_matches(&pattern(b"*.conf"), b"*.conf")
                    .is_ok()
            );
            // Then
            let expected: Vec<BString> = [b"a.conf".as_slice(), b"raw-\xff.conf", b"z.conf"]
                .iter()
                .map(|name| {
                    BString::from(
                        root.join(ffi::OsStr::from_bytes(name))
                            .as_os_str()
                            .as_bytes(),
                    )
                })
                .collect();
            assert_eq!(state.files(), &expected);
            assert!(
                state
                    .append_glob_matches(&pattern(b"literal\\*.txt"), b"literal\\*.txt")
                    .is_ok()
            );
            assert_eq!(
                state
                    .files()
                    .last()
                    .unwrap()
                    .as_slice(),
                root.join("literal*.txt")
                    .as_os_str()
                    .as_bytes()
            );
            let count = state
                .files()
                .len();
            assert_eq!(
                {
                    state
                        .append_glob_matches(&pattern(b"missing*"), b"missing*")
                        .unwrap_err()
                        .message()
                },
                b"No such file or directory: missing*"
            );
            assert_eq!(
                state
                    .files()
                    .len(),
                count,
                "no-match must not append the pattern"
            );
        }
    }
}
