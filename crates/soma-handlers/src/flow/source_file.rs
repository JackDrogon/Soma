use std::borrow::Cow;
use std::mem;

use bstr::BString;
use soma_client::client_flags::ClientFlags;
use soma_client::client_registry::ClientRegistry;
use soma_client::client_view::server_client_get_cwd;
use soma_client::file::client_files::ClientFiles;
use soma_command::command_borrow::CommandBorrow;
use soma_command::configuration::causes::cfg_print_causes_by_id;
use soma_command::configuration::load::load_cfg_from_buffer;
use soma_command::pending::file_operation::FileOperation;
use soma_command::pending::file_wait::{FileDone, FileWait};
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::cmd_cx::CmdCx;
use soma_command::queue::command_pins::CommandPins;
use soma_command::queue::executor::{CmdAsync, CommandFailure, CommandResult};
use soma_command::queue::queues::CommandQueues;
use soma_error::error::sink_bytes::built_bytes;
use soma_error::error::{ConfigError, Error};
use soma_format::expander::format_single_from_target;
use soma_id::model_key::ClientKey;
use soma_id::queue_item::QueueItemId;
use soma_language::cmd_parse_flags::CmdParseFlags;
use soma_log::log_bytes::LogBytes;
use soma_platform::glob::glob_matches;
use soma_text::c_string::c_string_bytes;

/// Builds source-file's sequential reads and queue-positioned completion in one command task.
pub(crate) const SOURCE_FILE: CmdAsync = |cx| Box::pin(source_file(cx));

/// Preserves exec's first-poll result, then resumes each read outside the original control block.
async fn source_file(cx: CmdCx) -> CommandResult {
    // Step 1: enter depth, retain the client and expand every path before starting any read.
    let (mut request, expansion_error) = cx
        .step(SourceFileRequest::prepare)
        .await?;

    // The loop owns the paths while the request itself moves in and out of each step.
    let paths = mem::take(&mut request.files);
    if paths.is_empty() {
        // Nothing to read: C completes inside exec and returns the expansion result, whose errors it already reported.
        cx.step(move |ctx| request.complete(ctx.command_borrow()))
            .await;
        return match expansion_error {
            Some(error) => Err(CommandFailure::Reported(error)),
            None => Ok(()),
        };
    }

    // Step 2: each completed file advances the insertion anchor before the next read begins.
    for path in paths {
        let (reading, wait) = cx
            .step(move |ctx| request.start_read(ctx.command_borrow(), &path))
            .await;

        let done = wait.await;

        request = cx
            .step(move |ctx| reading.load(ctx.command_borrow(), done))
            .await;
    }

    // Step 3: completion must run behind sourced commands, not when their reads finish.
    cx.step(move |ctx| request.complete(ctx.command_borrow()))
        .await;

    Ok(())
}

/// Owns source-file's client pin, parse policy and insertion anchor through its final queued task.
struct SourceFileRequest {
    /// The invoking client, kept alive until the completion item has run.
    pins: CommandPins,
    /// The waiting source-file item: read errors are reported on it and parsing uses its target.
    item: QueueItemId,
    flags: CmdParseFlags,
    /// Insertion anchor: starts at the source-file item, then moves to each file's last queued command, so files run
    /// in argument order and the completion item runs after all of them.
    after: QueueItemId,
    /// Any expansion or parse failure; it becomes the exit status of a client without a session.
    has_failed: bool,
    /// Expanded paths in argument and glob order; the task takes them before the first read.
    files: Vec<BString>,
}

impl SourceFileRequest {
    const CMD_SOURCE_FILE_DEPTH_LIMIT: usize = 50;

    /// Ports exec's admission and path collection without keeping role state across reads.
    fn prepare(ctx: &mut CmdCtx<'_, '_>) -> Result<(Self, Option<Error>), CommandFailure> {
        let (mut request, is_control_client) = Self::begin(ctx)?;

        // `-q` hides missing files and `-n` parses without running. Verbose echo comes from `-v` or the caller's own
        // parse flags, but never for a control client: its output is framed protocol, not a terminal to echo into.
        request.flags = {
            let command = ctx.command();
            let arguments = command.args();
            let mut flags = CmdParseFlags::empty();

            if arguments.flag_count(b'q') != 0 {
                flags |= CmdParseFlags::QUIET;
            }
            if arguments.flag_count(b'n') != 0 {
                flags |= CmdParseFlags::PARSE_ONLY;
            }

            let is_verbose_requested = arguments.flag_count(b'v') != 0
                || command
                    .parse_flags()
                    .contains(CmdParseFlags::VERBOSE);
            if is_verbose_requested && !is_control_client {
                flags |= CmdParseFlags::VERBOSE;
            }

            flags
        };

        // No target session, as C's `server_client_get_cwd(c, NULL)`: relative paths resolve against the client's cwd
        // (or its attached session's), never the `-t` target's.
        let directory = server_client_get_cwd(
            ctx.command_borrow()
                .clients(),
            request
                .pins
                .client(),
            None,
        );
        let cwd = Self::cmd_source_file_quote_for_glob(&directory);
        let error = request.collect_paths(ctx, &cwd);
        request.has_failed = error.is_some();

        Ok((request, error))
    }

    /// Makes cwd bytes literal in a glob; preserves raw bytes and the C string boundary.
    /// An associated function rather than a local one because its byte-level edge cases are tested directly.
    fn cmd_source_file_quote_for_glob(path: &[u8]) -> Vec<u8> {
        let path = c_string_bytes(path);
        let mut quoted = Vec::with_capacity(path.len() * 2);

        for &byte in path {
            // C escapes every ASCII byte that is not alphanumeric or `/`, so `[`, `*` and spaces in the cwd
            // match literally; bytes from 0x80 up pass through unchanged.
            let is_glob_special = byte.is_ascii() && !byte.is_ascii_alphanumeric() && byte != b'/';
            if is_glob_special {
                quoted.push(b'\\');
            }
            quoted.push(byte);
        }

        quoted
    }

    /// Refuses nesting before acquiring any pin, matching cmd_source_file_exec's error boundary.
    fn begin(ctx: &CmdCtx<'_, '_>) -> Result<(Self, bool), CommandFailure> {
        /// The nesting level just entered, and whether the sourcing client is in control mode.
        struct EnteredDepth {
            depth: usize,
            is_control_client: bool,
        }

        let command = ctx.command_borrow();
        let client = ctx.client_key();

        // A client counts its own nesting; without one (config files, clientless queues) the count is global.
        // Either way the limit is checked before entering, so a refusal leaves the depth unchanged.
        let enter_client_depth = |clients: &mut ClientRegistry, key: ClientKey| {
            let client = clients
                .client_mut(key)
                .expect("queued client remains registered");
            if client.source_file_depth() >= Self::CMD_SOURCE_FILE_DEPTH_LIMIT {
                return None;
            }

            let is_control_client = client
                .flags()
                .contains(ClientFlags::CONTROL);
            Some(EnteredDepth {
                depth: client.enter_source_file(),
                is_control_client,
            })
        };
        let entered = match client {
            Some(key) => command
                .clients()
                .with_clients_mut(|clients| enter_client_depth(clients, key)),
            None => command
                .command_state()
                .begin_source_file(Self::CMD_SOURCE_FILE_DEPTH_LIMIT)
                .map(|depth| EnteredDepth {
                    depth,
                    is_control_client: false,
                }),
        };

        let Some(entered) = entered else {
            let error = Error::from(ConfigError::ConfigFileNestingLimit);
            ctx.report(&error);
            return Err(CommandFailure::Reported(error));
        };
        soma_log::log_debug!("cmd_source_file_exec: depth now {}", entered.depth);

        // The first file's commands go right after this item; `after` then follows the last queued command.
        let request = Self {
            pins: CommandPins::retain(command, client, None, b"cmd_source_file_exec"),
            item: ctx.item_id(),
            flags: CmdParseFlags::empty(),
            after: ctx.item_id(),
            has_failed: false,
            files: Vec::new(),
        };
        Ok((request, entered.is_control_client))
    }

    /// Attempts every argument in order; the last reported expansion error determines exec's result.
    fn collect_paths(&mut self, ctx: &CmdCtx<'_, '_>, cwd: &[u8]) -> Option<Error> {
        let arguments = ctx
            .command()
            .args();
        let mut error = None;

        for index in 0..arguments.count() {
            let argument = arguments
                .string(index)
                .expect("source-file paths must be text");
            if let Some(failure) = self.collect_path(ctx, cwd, argument) {
                error = Some(failure);
            }
        }

        error
    }

    /// One iteration of cmd_source_file_exec's path loop; returns the error it reported, if any.
    fn collect_path(&mut self, ctx: &CmdCtx<'_, '_>, cwd: &[u8], argument: &[u8]) -> Option<Error> {
        // With `-F`, the argument is a format expanded against the item's target before globbing.
        let is_format = ctx
            .command()
            .args()
            .flag_count(b'F')
            != 0;
        let path: Cow<'_, [u8]> = if is_format {
            let formats = ctx
                .command_borrow()
                .formats();
            Cow::Owned(format_single_from_target(formats, ctx.item_id(), argument).into())
        } else {
            Cow::Borrowed(argument)
        };

        // `-` is the client's stdin: read as one file and never globbed.
        if path.as_ref() == b"-" {
            self.add_path(BString::from(b"-"));
            return None;
        }

        // A relative argument is joined to the quoted cwd. Only the cwd is quoted, so the argument's own
        // metacharacters still expand.
        let is_absolute = path.first() == Some(&b'/');
        let pattern = if is_absolute {
            built_bytes(|output| output.bytes(&path))
        } else {
            built_bytes(|output| {
                output.bytes(cwd);
                output.bytes(b"/");
                output.bytes(c_string_bytes(&path));
            })
        };
        soma_log::log_debug!("cmd_source_file_exec: {}", LogBytes::new(&pattern));

        // Glob fails here only when nothing matches, which is exactly what C's `-q` hides (GLOB_NOMATCH).
        let Err(failure) = self.append_glob_matches(&pattern, &path) else {
            return None;
        };
        if self
            .flags
            .contains(CmdParseFlags::QUIET)
        {
            return None;
        }

        ctx.report(&failure);
        Some(failure)
    }

    /// Appends every match in glob order; a failed pattern is never added as a file. A method rather than a local
    /// function because match order and the failure case are tested directly.
    fn append_glob_matches(&mut self, pattern: &[u8], path: &[u8]) -> Result<(), Error> {
        for found in glob_matches(pattern, path)? {
            self.add_path(found);
        }

        Ok(())
    }

    /// Ports cmd_source_file_add: retains argument and glob order for sequential reading.
    fn add_path(&mut self, path: BString) {
        soma_log::log_debug!("cmd_source_file_add: {}", LogBytes::new(&path));
        self.files
            .push(path);
    }

    /// Starts one whole-file read through the client; the request travels with its wait.
    fn start_read(self, command: CommandBorrow<'_>, path: &[u8]) -> (Self, FileWait) {
        let client = self
            .pins
            .client();
        // `continuation`: the terminal event goes to this operation's waiter, not just closes the file.
        let admission = ClientFiles::new(command.clients()).read(client, path, /* continuation */ true);
        let wait = FileOperation::awaited(command, client, admission);

        (self, wait)
    }

    /// Ports cmd_source_file_done; returns the request with its advanced insertion anchor.
    fn load(mut self, command: CommandBorrow<'_>, done: FileDone) -> Self {
        // The path names the file to the parser after the bytes are taken.
        let path = done
            .path
            .clone();
        let buffer = match done.into_bytes() {
            Err(error) => {
                // Like C, an I/O failure is reported but does not change the saved result.
                CommandQueues::new(command)
                    .item(self.item)
                    .report(&error);
                return self;
            }
            Ok(buffer) if buffer.is_empty() => return self,
            Ok(buffer) => buffer,
        };

        // Sourced commands run against the source-file item's target and are inserted after `after`.
        let target = CommandQueues::new(command)
            .item(self.item)
            .target();
        match load_cfg_from_buffer(
            command,
            &buffer,
            &path,
            self.pins
                .client(),
            self.after,
            &target.snapshot(),
            self.flags,
        ) {
            // Parse errors are already recorded as config causes; only the exit status remembers them here.
            Err(_) => self.has_failed = true,
            // The next file's commands and the completion item go after this file's last command.
            Ok(Some(last)) => self.after = last,
            // Nothing was queued (an empty or `-n` parse); the anchor stays.
            Ok(None) => {}
        }

        self
    }

    /// Initial configuration discards ownership without leaving depth; normal completion is queue-positioned.
    fn complete(self, command: CommandBorrow<'_>) {
        // While the startup config loads, its own loader prints the causes; C frees the request here without
        // leaving depth, so dropping it (and its pin) is the whole completion.
        if !command
            .clients()
            .config()
            .is_finished()
        {
            return;
        }

        // A command-line `tmux source-file` reports failure through its exit code; an attached client keeps running.
        let mark_unattached_failed = |clients: &mut ClientRegistry, key: ClientKey| {
            let client = clients
                .client_mut(key)
                .expect("source-file retains its client");
            if client
                .session_key()
                .is_none()
            {
                client.set_exit_status(1);
            }
        };
        if self.has_failed
            && let Some(key) = self
                .pins
                .client()
        {
            command
                .clients()
                .with_clients_mut(|clients| mark_unattached_failed(clients, key));
        }

        // Depth and causes must wait for the sourced commands, so the tail runs as a queue item behind them;
        // that item's single state step is `finish`.
        let after = self.after;
        let tasks = command
            .command_state()
            .tasks();
        tasks.insert_after(command, after, b"cmd_source_file_complete_cb", move |task, item| {
            Box::pin(async move {
                task.step(move |command, _| {
                    self.finish(command, item);
                    Ok(())
                })
                .await
            })
        });
    }

    /// Ports cmd_source_file_complete_cb, run when the queue reaches the completion item: leaves depth, prints the
    /// causes, then submits the pin release.
    fn finish(self, command: CommandBorrow<'_>, item: QueueItemId) {
        let depth = match self
            .pins
            .client()
        {
            Some(key) => command
                .clients()
                .with_clients_mut(|clients| {
                    clients
                        .client_mut(key)
                        .expect("source-file retains its client")
                        .leave_source_file()
                }),
            None => command
                .command_state()
                .finish_source_file(),
        };
        soma_log::log_debug!("cmd_source_file_complete_cb: depth now {depth}");

        cfg_print_causes_by_id(command, item);
        drop(self);
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::fs;
    use std::os::unix::ffi::OsStrExt;
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::task::{Context, Poll, Waker};

    use soma_client::client_view::ClientView;
    use soma_client::exit_reply::ExitReply;
    use soma_client::file::client_file_registry::FileScope;
    use soma_command::parser::entry;
    use soma_command::queue::command_tasks::AdmittedTask;
    use soma_error::error::Message;
    use soma_id::model_key::ClientKey;
    use soma_queue::continuation::Continuation;
    use soma_queue::queue_item::{ItemLifecycle, QueueItemKind};
    use soma_queue::queue_item_batch::cmdq_get_command;
    use soma_queue::queue_owner::QueueOwner;
    use soma_test_harness::{child_run, local_runtime};

    use super::*;
    use crate::test_fixtures;
    use crate::test_fixtures::root::control;
    use crate::test_fixtures::{CommandFixture, IoFixture};

    /// Owns real queue/file/task stores and control output; each test has one role driver.
    struct SourceScene {
        // The test and I/O driver share the fixture just as a role and its driver share the root.
        core: Rc<CommandFixture>,
        driver: IoFixture,
        client: ClientKey,
        directory: PathBuf,
    }

    impl SourceScene {
        fn new() -> Self {
            let core = test_fixtures::test_core();
            test_fixtures::initialize_options(core.mux_borrow());
            let client = control::queued_client(&core);
            ClientView::new(core.client_borrow(), client).update(|client| {
                client.apply_flags(ClientFlags::CONTROL, ClientFlags::empty());
            });
            let driver = IoFixture::start(Rc::clone(&core)).unwrap();
            Self {
                core,
                driver,
                client,
                directory: child_run::new_run_root("source-file-async"),
            }
        }

        fn finish_loading(&mut self) {
            test_fixtures::finish_loading(
                self.core
                    .command_borrow(),
                &mut self
                    .driver
                    .io_context(),
            );
        }

        /// Uses the local-file branch rather than requiring a client-process peer in this fixture.
        fn use_local_reads(&self) {
            ClientView::new(
                self.core
                    .client_borrow(),
                self.client,
            )
            .update(|client| {
                client.apply_flags(ClientFlags::ATTACHED, ClientFlags::empty());
            });
        }

        fn write(&self, name: &[u8], bytes: &[u8]) -> PathBuf {
            let path = self
                .directory
                .join(OsStr::from_bytes(name));
            fs::write(&path, bytes).unwrap();
            path
        }

        fn enqueue(&self, text: &[u8], client: Option<ClientKey>) -> QueueItemId {
            let command = self
                .core
                .command_borrow();
            let list = entry::parse(command, text, None).unwrap();
            command
                .clients()
                .admission()
                .append(client, cmdq_get_command(list, None));
            let owner = client.map_or(QueueOwner::Global, QueueOwner::Client);
            command
                .clients()
                .queue()
                .with_queue(owner, |queue| {
                    queue
                        .items()
                        .front()
                        .copied()
                })
                .unwrap()
        }

        fn drain(&mut self, client: Option<ClientKey>) -> u32 {
            use soma_command::queue::queues::cmdq_next;
            cmdq_next(
                self.core
                    .command_borrow(),
                client,
                &mut self
                    .driver
                    .io_context(),
            )
        }

        fn admitted(&self) -> AdmittedTask {
            self.core
                .command_borrow()
                .command_state()
                .tasks()
                .take_admitted()
                .expect("source-file waits")
        }

        fn poll(&mut self, task: &mut AdmittedTask) -> Poll<CommandResult> {
            task.task
                .poll_in(
                    self.core
                        .command_borrow(),
                    &mut self
                        .driver
                        .io_context(),
                    &mut Context::from_waker(Waker::noop()),
                )
        }

        fn finish(&mut self, mut task: AdmittedTask) {
            let Poll::Ready(result) = self.poll(&mut task) else {
                panic!("source-file still waits")
            };
            assert!(result.is_ok(), "read completions continue even after earlier expansion errors: {result:?}");
            let command = self
                .core
                .command_borrow();
            command
                .command_state()
                .tasks()
                .finish(
                    command,
                    &mut self
                        .driver
                        .io_context(),
                    task.id,
                    result,
                );
        }

        fn deliver_read(&self) {
            use soma_command::pending::file_operation;
            let command = self
                .core
                .command_borrow();
            let files = ClientFiles::new(command.clients()).keys(FileScope::Role);
            assert_eq!(files.len(), 1, "only the current file may have started");
            assert!(file_operation::deliver_completion(command, files[0]));
        }

        fn depth(&self) -> usize {
            self.core
                .client_borrow()
                .with_clients(|clients| {
                    clients
                        .client(self.client)
                        .unwrap()
                        .source_file_depth()
                })
        }

        fn pins(&self) -> usize {
            self.core
                .client_borrow()
                .with_clients(|clients| clients.client_pins(self.client))
                .unwrap()
        }

        fn apply_releases(&self) {
            let command = self
                .core
                .command_borrow();
            command
                .command_state()
                .apply_releases(command);
        }

        fn replies(&self) -> Vec<Vec<u8>> {
            control::replies(&self.core, self.client)
        }

        fn queued(&self) -> Vec<QueueItemId> {
            self.core
                .client_borrow()
                .queue()
                .with_queue(QueueOwner::Client(self.client), |queue| {
                    queue
                        .items()
                        .iter()
                        .copied()
                        .collect()
                })
        }

        fn assert_one_error(&self, message: &[u8]) {
            let replies = self.replies();
            assert_eq!(
                replies
                    .iter()
                    .filter(|line| line.as_slice() == message)
                    .count(),
                1,
                "{replies:?}"
            );
            assert_eq!(
                replies
                    .iter()
                    .filter(|line| line.starts_with(b"%error "))
                    .count(),
                1,
                "{replies:?}"
            );
        }
    }

    impl Drop for SourceScene {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.directory).unwrap();
        }
    }

    #[test]
    fn nesting_limit_refuses_once_before_reading_or_pinning() {
        local_runtime::run_local(|| async {
            let mut scene = SourceScene::new();
            scene.finish_loading();
            ClientView::new(
                scene
                    .core
                    .client_borrow(),
                scene.client,
            )
            .update(|client| {
                for _ in 0..SourceFileRequest::CMD_SOURCE_FILE_DEPTH_LIMIT {
                    client.enter_source_file();
                }
            });
            scene.enqueue(b"source-file /unused.conf", Some(scene.client));
            let pins = scene.pins();
            assert_eq!(scene.drain(Some(scene.client)), 1);
            scene.assert_one_error(b"too many nested files");
            assert_eq!(scene.depth(), SourceFileRequest::CMD_SOURCE_FILE_DEPTH_LIMIT);
            assert_eq!(scene.pins(), pins - 1, "refusal must not retain a request");
            assert!(
                ClientFiles::new(
                    scene
                        .core
                        .client_borrow()
                )
                .keys(FileScope::Client(scene.client))
                .is_empty()
            );
            assert!(
                scene
                    .core
                    .command_borrow()
                    .command_state()
                    .tasks()
                    .take_admitted()
                    .is_none()
            );
        })
        .unwrap();
    }

    #[test]
    fn clientless_nesting_limit_reports_once() {
        local_runtime::run_local(|| async {
            let mut scene = SourceScene::new();
            scene.finish_loading();
            let command = scene
                .core
                .command_borrow();
            for _ in 0..SourceFileRequest::CMD_SOURCE_FILE_DEPTH_LIMIT {
                assert!(
                    command
                        .command_state()
                        .begin_source_file(SourceFileRequest::CMD_SOURCE_FILE_DEPTH_LIMIT)
                        .is_some()
                );
            }
            scene.enqueue(b"source-file /unused.conf", None);
            assert_eq!(scene.drain(None), 1);
            let messages = scene
                .core
                .ui_borrow()
                .message_log()
                .newest_first();
            assert_eq!(
                messages
                    .iter()
                    .filter(|message| message.text == b"message: too many nested files")
                    .count(),
                1
            );
            assert!(
                ClientFiles::new(
                    scene
                        .core
                        .client_borrow()
                )
                .keys(FileScope::Role)
                .is_empty()
            );
        })
        .unwrap();
    }

    #[test]
    fn clientless_completion_restores_depth_only_when_its_queue_item_runs() {
        local_runtime::run_local(|| async {
            let mut scene = SourceScene::new();
            scene.finish_loading();
            let command = scene
                .core
                .command_borrow();
            assert_eq!(
                command
                    .command_state()
                    .begin_source_file(50),
                Some(1)
            );
            let path = scene.write(b"global.conf", b"display-message -p global\n");
            scene.enqueue(format!("source-file '{}'", path.display()).as_bytes(), None);
            assert_eq!(scene.drain(None), 0);
            let task = scene.admitted();
            scene.deliver_read();
            scene.finish(task);
            assert_eq!(
                scene
                    .core
                    .command_borrow()
                    .command_state()
                    .begin_source_file(2),
                None
            );
            assert_eq!(scene.drain(None), 2);
            assert_eq!(
                scene
                    .core
                    .command_borrow()
                    .command_state()
                    .finish_source_file(),
                0
            );
        })
        .unwrap();
    }

    #[test]
    fn a_missing_path_is_reported_once() {
        local_runtime::run_local(|| async {
            let mut scene = SourceScene::new();
            scene.finish_loading();
            scene.enqueue(b"source-file /nonexistent-soma-source-flags/missing.conf", Some(scene.client));
            assert_eq!(scene.drain(Some(scene.client)), 2, "no read means completion is immediately runnable");
            scene.assert_one_error(b"No such file or directory: /nonexistent-soma-source-flags/missing.conf");
            assert_eq!(scene.depth(), 0);
            scene.apply_releases();
            assert_eq!(scene.pins(), 1);
        })
        .unwrap();
    }

    #[test]
    fn quiet_skips_missing_glob_paths_without_a_message() {
        local_runtime::run_local(|| async {
            let mut scene = SourceScene::new();
            scene.finish_loading();
            scene.enqueue(b"source-file -q /nonexistent-soma-source-flags/missing.conf", Some(scene.client));
            assert_eq!(scene.drain(Some(scene.client)), 2);
            let replies = scene.replies();
            assert_eq!(replies.len(), 2, "quiet has only begin/end: {replies:?}");
            assert!(replies[0].starts_with(b"%begin "));
            assert!(replies[1].starts_with(b"%end "));
            assert_eq!(scene.depth(), 0);
        })
        .unwrap();
    }

    #[test]
    fn all_paths_failing_reports_each_once_and_prunes_the_group() {
        local_runtime::run_local(|| async {
            let mut scene = SourceScene::new();
            scene.finish_loading();
            scene.enqueue(b"source-file /nonexistent-soma-source-first /nonexistent-soma-source-second; display-message -p pruned", Some(scene.client));
            assert_eq!(scene.drain(Some(scene.client)), 2);
            scene.assert_one_error(b"No such file or directory: /nonexistent-soma-source-first");
            scene.assert_one_error(b"No such file or directory: /nonexistent-soma-source-second");
            assert!(!scene.replies().iter().any(|line| line == b"pruned"));
            assert_eq!(scene.depth(), 0);
        }).unwrap();
    }

    #[test]
    fn files_load_in_order_and_completion_alone_releases_depth_and_prints_causes() {
        local_runtime::run_local(|| async {
            let mut scene = SourceScene::new();
            scene.finish_loading();
            scene.use_local_reads();
            let first = scene.write(b"first.conf", b"display-message -p first\nkill-server\n");
            let second = scene.write(b"second.conf", b"display-message -p second\nkill-server\n");
            ClientView::new(
                scene
                    .core
                    .client_borrow(),
                scene.client,
            )
            .update(|client| {
                client.enter_source_file();
            });
            let source =
                format!("source-file '{}' '{}'; display-message -p tail", first.display(), second.display());
            let item = scene.enqueue(source.as_bytes(), Some(scene.client));
            assert_eq!(scene.drain(Some(scene.client)), 0);
            let mut task = scene.admitted();
            assert_eq!(scene.depth(), 2);
            scene.deliver_read();
            assert!(
                scene
                    .poll(&mut task)
                    .is_pending(),
                "the second file waits independently"
            );
            scene.deliver_read();
            scene.finish(task);
            assert_eq!(scene.depth(), 2, "read completion must not leave depth");
            assert_eq!(
                scene
                    .core
                    .client_borrow()
                    .queue()
                    .with_item(item, |item| item.lifecycle()),
                ItemLifecycle::Fired
            );
            let queued = scene.queued();
            assert_eq!(queued.len(), 7);
            assert!(
                scene
                    .core
                    .client_borrow()
                    .queue()
                    .with_item(queued[5], |item| matches!(
                        item.kind(),
                        QueueItemKind::Continuation(Some(Continuation::Task { .. }))
                    ))
            );
            scene
                .core
                .client_borrow()
                .config()
                .push_cause(b"deferred cause".to_vec());
            assert_eq!(scene.drain(Some(scene.client)), 1);
            assert_eq!(scene.depth(), 2);
            assert!(
                scene
                    .core
                    .client_borrow()
                    .config()
                    .has_causes()
            );
            assert!(
                scene
                    .replies()
                    .iter()
                    .any(|line| line == b"first")
            );
            assert!(
                !scene
                    .replies()
                    .iter()
                    .any(|line| line == b"second")
            );
            let pause = scene.queued()[0];
            scene
                .core
                .client_borrow()
                .queue()
                .continue_item(pause);
            assert_eq!(scene.drain(Some(scene.client)), 1);
            assert_eq!(scene.depth(), 2);
            assert!(
                scene
                    .core
                    .client_borrow()
                    .config()
                    .has_causes()
            );
            let pause = scene.queued()[0];
            scene
                .core
                .client_borrow()
                .queue()
                .continue_item(pause);
            assert_eq!(scene.drain(Some(scene.client)), 2, "completion then the original tail");
            assert_eq!(scene.depth(), 1);
            assert!(
                !scene
                    .core
                    .client_borrow()
                    .config()
                    .has_causes()
            );
            let replies = scene.replies();
            let position = |text: &[u8]| {
                replies
                    .iter()
                    .position(|line| line.as_slice() == text)
                    .unwrap()
            };
            assert!(position(b"first") < position(b"second"));
            assert!(position(b"second") < position(b"%config-error deferred cause"));
            assert!(position(b"%config-error deferred cause") < position(b"tail"));
            scene.apply_releases();
            assert_eq!(scene.pins(), 1);
        })
        .unwrap();
    }

    #[test]
    fn failed_glob_with_a_file_waits_then_continues_and_sets_unattached_exit_status() {
        local_runtime::run_local(|| async {
            let mut scene = SourceScene::new();
            scene.finish_loading();
            scene.use_local_reads();
            let path = scene.write(b"matched.conf", b"display-message -p matched\n");
            let text = format!(
                "source-file /nonexistent-soma-source-mixed '{}'; display-message -p tail",
                path.display()
            );
            scene.enqueue(text.as_bytes(), Some(scene.client));
            assert_eq!(scene.drain(Some(scene.client)), 0);
            let task = scene.admitted();
            let initial = scene.replies();
            assert_eq!(
                initial
                    .iter()
                    .filter(
                        |line| line.as_slice() == b"No such file or directory: /nonexistent-soma-source-mixed"
                    )
                    .count(),
                1
            );
            assert!(
                initial
                    .last()
                    .unwrap()
                    .starts_with(b"%end "),
                "a file makes exec return Wait, not Error"
            );
            scene.deliver_read();
            scene.finish(task);
            assert!(
                scene
                    .core
                    .client_borrow()
                    .with_clients(|clients| matches!(
                        clients
                            .client(scene.client)
                            .unwrap()
                            .exit_reply(),
                        ExitReply::Exit {
                            status: 1,
                            ..
                        }
                    ))
            );
            assert_eq!(scene.depth(), 1);
            assert_eq!(scene.drain(Some(scene.client)), 3);
            assert_eq!(scene.depth(), 0);
            let replies = scene.replies();
            assert!(
                replies
                    .iter()
                    .any(|line| line == b"matched")
            );
            assert!(
                replies
                    .iter()
                    .any(|line| line == b"tail")
            );
            assert!(
                !replies
                    .iter()
                    .any(|line| line.starts_with(b"%error "))
            );
        })
        .unwrap();
    }

    #[test]
    fn unfinished_config_completion_releases_client_without_queuing_or_leaving_depth() {
        local_runtime::run_local(|| async {
            let mut scene = SourceScene::new();
            scene.enqueue(b"source-file -q /nonexistent-soma-source-startup", Some(scene.client));
            assert_eq!(scene.drain(Some(scene.client)), 1);
            assert!(
                scene
                    .queued()
                    .is_empty()
            );
            assert_eq!(scene.depth(), 1);
            assert_eq!(scene.pins(), 2, "request release is deferred");
            scene.apply_releases();
            assert_eq!(scene.pins(), 1);
            assert!(
                scene
                    .core
                    .command_borrow()
                    .command_state()
                    .tasks()
                    .take_admitted()
                    .is_none()
            );
        })
        .unwrap();
    }

    #[test]
    fn removing_a_read_wait_drops_the_request_at_the_next_release_boundary() {
        local_runtime::run_local(|| async {
            let mut scene = SourceScene::new();
            scene.finish_loading();
            scene.use_local_reads();
            let path = scene.write(b"pending.conf", b"display-message -p must-not-run\n");
            let item = scene.enqueue(format!("source-file '{}'", path.display()).as_bytes(), Some(scene.client));
            assert_eq!(scene.drain(Some(scene.client)), 0);
            let pins = scene.pins();
            // Force removal through the production queue drain while terminal file delivery is still pending.
            scene
                .core
                .client_borrow()
                .queue()
                .continue_item(item);
            assert_eq!(scene.drain(Some(scene.client)), 0);
            assert_eq!(scene.pins(), pins - 1, "only the queue pin releases synchronously");
            scene.apply_releases();
            assert_eq!(scene.pins(), pins - 2, "the dropped request releases at apply_releases");
            assert_eq!(scene.depth(), 1, "cancellation does not execute completion");
            assert!(
                scene
                    .core
                    .command_borrow()
                    .command_state()
                    .tasks()
                    .take_admitted()
                    .is_none()
            );
            scene.deliver_read();
            assert_eq!(scene.pins(), 1);
            assert_eq!(scene.drain(Some(scene.client)), 0);
            assert!(
                !scene
                    .replies()
                    .iter()
                    .any(|line| line == b"must-not-run")
            );
        })
        .unwrap();
    }

    #[test]
    fn canceling_queued_completion_only_releases_ownership() {
        local_runtime::run_local(|| async {
            let mut scene = SourceScene::new();
            scene.finish_loading();
            scene.use_local_reads();
            let path = scene.write(b"empty.conf", b"");
            scene.enqueue(format!("source-file '{}'", path.display()).as_bytes(), Some(scene.client));
            scene.drain(Some(scene.client));
            let task = scene.admitted();
            scene.deliver_read();
            scene.finish(task);
            let completion = scene.queued()[1];
            scene
                .core
                .client_borrow()
                .queue()
                .with_item_mut(completion, |item| item.set_lifecycle(ItemLifecycle::Fired));
            scene
                .core
                .client_borrow()
                .config()
                .push_cause(b"not printed".to_vec());
            assert_eq!(scene.drain(Some(scene.client)), 0);
            assert_eq!(scene.depth(), 1);
            assert!(
                scene
                    .core
                    .client_borrow()
                    .config()
                    .has_causes()
            );
            scene.apply_releases();
            assert_eq!(scene.pins(), 1);
        })
        .unwrap();
    }

    #[test]
    fn punctuation_is_escaped_and_non_utf8_bytes_are_preserved() {
        let quoted = SourceFileRequest::cmd_source_file_quote_for_glob(b"/a-z_09/[x]/*?\\/\xff");
        assert_eq!(quoted, b"/a\\-z\\_09/\\[x\\]/\\*\\?\\\\/\xff");
    }

    #[test]
    fn nul_ends_the_quoted_path() {
        assert_eq!(SourceFileRequest::cmd_source_file_quote_for_glob(b"/cwd\0ignored[*]"), b"/cwd");
    }

    #[test]
    fn ordered_matches_and_refusals() {
        local_runtime::run_local(|| async {
            let mut scene = SourceScene::new();
            for name in [b"z.conf".as_slice(), b"a.conf", b"raw-\xff.conf", b".hidden.conf", b"literal*.txt"] {
                scene.write(name, b"");
            }
            let item = scene.enqueue(b"wait-for anchor", None);
            let mut request = SourceFileRequest {
                pins: CommandPins::retain(
                    scene
                        .core
                        .command_borrow(),
                    None,
                    None,
                    b"glob test",
                ),
                item,
                after: item,
                flags: CmdParseFlags::empty(),
                has_failed: false,
                files: Vec::new(),
            };
            let pattern = |suffix: &[u8]| {
                built_bytes(|output| {
                    output.bytes(
                        scene
                            .directory
                            .as_os_str()
                            .as_bytes(),
                    );
                    output.bytes(b"/");
                    output.bytes(suffix);
                })
            };
            request
                .append_glob_matches(&pattern(b"*.conf"), b"*.conf")
                .unwrap();
            let expected: Vec<BString> = [b"a.conf".as_slice(), b"raw-\xff.conf", b"z.conf"]
                .iter()
                .map(|name| {
                    BString::from(
                        scene
                            .directory
                            .join(OsStr::from_bytes(name))
                            .as_os_str()
                            .as_bytes(),
                    )
                })
                .collect();
            assert_eq!(request.files, expected);
            request
                .append_glob_matches(&pattern(b"literal\\*.txt"), b"literal\\*.txt")
                .unwrap();
            assert_eq!(
                request
                    .files
                    .last()
                    .unwrap()
                    .as_slice(),
                scene
                    .directory
                    .join("literal*.txt")
                    .as_os_str()
                    .as_bytes()
            );
            let count = request
                .files
                .len();
            assert_eq!(
                request
                    .append_glob_matches(&pattern(b"missing*"), b"missing*")
                    .unwrap_err()
                    .message(),
                b"No such file or directory: missing*"
            );
            assert_eq!(
                request
                    .files
                    .len(),
                count
            );
            assert_eq!(scene.drain(None), 1);
        })
        .unwrap();
    }
}
