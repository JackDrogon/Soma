use soma_client::client_view::server_client_get_cwd;
use soma_command::args::prepared_command_state::{args_make_commands_prepare, commands, release_prepared};
use soma_command::command_borrow::CommandBorrow;
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::cmd_cx::CmdCx;
use soma_command::queue::command_pins::CommandPins;
use soma_command::queue::executor::{CmdAsync, CommandResult};
use soma_command::queue::queues::CommandQueues;
use soma_command::queue::task_cx::TaskCx;
use soma_error::error::{Message, ProcessError, Result};
use soma_format::expander::format_single_from_target;
use soma_id::queue_item::QueueItemId;
use soma_job::job::JobNotifications;
use soma_job::job_completion::{JobCompletion, JobOutcome};
use soma_queue::prepared_command::PreparedCommand;
use soma_queue::queue_item_batch::cmdq_get_command;
use soma_server::job_launch::JobSpec;
use soma_server::server_io::ServerIo;
use soma_ui::status::status_line::status_message_plain;

/// Builds if-shell's exec and job-completion flow in its command task.
pub(crate) const IF_SHELL: CmdAsync = |cx| Box::pin(if_shell(cx));

/// Starts inside the initial control block; only the waiting callback may outlive that block.
async fn if_shell(cx: CmdCx) -> CommandResult {
    // Step 1: exec expands, prepares and launches before returning Normal or Wait.
    let Some((request, completion)) = cx
        .step(IfShellRequest::prepare)
        .await?
    else {
        return Ok(());
    };

    // Step 2: background work outlives the item; the foreground item waits for the callback.
    if request
        .item
        .is_none()
    {
        cx.task()
            .step(move |command, _| {
                command
                    .command_state()
                    .tasks()
                    .spawn_detached(move |task| Box::pin(request.run(task, completion)));
            })
            .await;
        return Ok(());
    }

    request
        .run(
            cx.task()
                .clone(),
            completion,
        )
        .await
}

/// Owns both branches until the callback finishes, without retaining role state across the wait.
struct IfShellRequest {
    // Field order preserves cmd_if_shell_free: client, else parser client, if parser client.
    pins: CommandPins,
    _else_pin: Option<CommandPins>,
    _if_pin: Option<CommandPins>,
    cmd_else: Option<Box<PreparedCommand>>,
    cmd_if: Box<PreparedCommand>,
    item: Option<QueueItemId>,
}

impl IfShellRequest {
    /// Ports cmd_if_shell_exec; initial errors are returned unreported for the fire path.
    fn prepare(ctx: &mut CmdCtx<'_, '_>) -> Result<Option<(Self, JobCompletion)>> {
        // Step 1: format-only selection inserts immediately and needs no asynchronous work.
        let command = ctx.command();
        let arguments = command.args();
        let command_pack = ctx.command_borrow();
        let clients = command_pack.clients();
        let shell_format = arguments
            .string(0)
            .expect("if-shell requires a shell command");
        let shell_command = format_single_from_target(command_pack.formats(), ctx.item_id(), shell_format);

        if arguments.flag_count(b'F') != 0 {
            let index = if !shell_command.is_empty() && shell_command[0] != b'0' {
                1
            } else if arguments.count() == 3 {
                2
            } else {
                return Ok(None);
            };

            // args_make_commands_now reports errors itself; the async executor must be the sole reporter.
            let mut prepared = args_make_commands_prepare(
                command_pack,
                command,
                ctx.item_id(),
                index,
                None,
                /* wait */ false,
                /* expand */ false,
            );
            let list = commands(command_pack, &mut prepared, &[]);
            release_prepared(command_pack, prepared);

            let new_item = cmdq_get_command(list?, Some(ctx.clone_state()));
            clients
                .admission()
                .insert_after(ctx.item_id(), new_item);
            return Ok(None);
        }

        // Step 2: each prepared branch transfers its existing pin to the request's RAII guard.
        let is_foreground = arguments.flag_count(b'b') == 0;
        let mut cmd_if = args_make_commands_prepare(
            command_pack,
            command,
            ctx.item_id(),
            1,
            None,
            is_foreground,
            /* expand */ false,
        );
        let mut cmd_else = (arguments.count() == 3).then(|| {
            args_make_commands_prepare(
                command_pack,
                command,
                ctx.item_id(),
                2,
                None,
                is_foreground,
                /* expand */ false,
            )
        });

        let client = if is_foreground {
            ctx.client_key()
        } else {
            ctx.target_client_key()
        };
        let pins = CommandPins::retain(command_pack, client, None, b"cmd_if_shell_exec");
        let else_pin = cmd_else
            .as_mut()
            .and_then(|prepared| prepared.take_pin())
            .map(|pin| CommandPins::from_client_pin(command_pack, pin));
        let if_pin = cmd_if
            .take_pin()
            .map(|pin| CommandPins::from_client_pin(command_pack, pin));

        let request = Self {
            pins,
            _else_pin: else_pin,
            _if_pin: if_pin,
            cmd_else,
            cmd_if,
            item: is_foreground.then_some(ctx.item_id()),
        };

        // Step 3: even background if-shell starts now and does not set JOB_NOWAIT.
        let session = ctx
            .target()
            .session_key();
        let cwd = server_client_get_cwd(clients, ctx.client_key(), session);

        request
            .start(
                command_pack,
                ctx.io(),
                JobSpec {
                    session,
                    cwd: Some(&cwd),
                    ..JobSpec::new(&shell_command)
                },
            )
            .map(Some)
    }

    /// Launches and claims completion in the same step; failure drops all request pins without reporting.
    fn start(
        self,
        command: CommandBorrow<'_>,
        io: &mut ServerIo<'_>,
        spec: JobSpec<'_>,
    ) -> Result<(Self, JobCompletion)> {
        let shell_command = spec.command;
        let Some(job) = io.run_job(command.server(), spec, JobNotifications::default()) else {
            return Err(ProcessError::JobNotStarted {
                command: shell_command.into(),
            }
            .into());
        };

        let completion = io
            .with_jobs(|jobs| jobs.await_completion(job))
            .expect("a newly launched if-shell job has no other completion waiter");
        Ok((self, completion))
    }

    /// Waits for the job pass before borrowing role state for cmd_if_shell_callback.
    async fn run(mut self, task: TaskCx, completion: JobCompletion) -> CommandResult {
        let outcome = completion.await;

        task.step(move |command, _| {
            if let JobOutcome::Finished {
                status,
                ..
            } = outcome
            {
                return self.complete(command, status);
            }
            Ok(())
        })
        .await?;

        Ok(())
    }

    /// Inserts the selected branch; only background parse failures report here instead of the task store.
    fn complete(&mut self, command: CommandBorrow<'_>, status: i32) -> Result<()> {
        let prepared = if status & 0x7f != 0 || (status & 0xff00) >> 8 != 0 {
            self.cmd_else
                .as_deref_mut()
        } else {
            Some(
                self.cmd_if
                    .as_mut(),
            )
        };
        let Some(prepared) = prepared else { return Ok(()) };

        let list = match commands(command, prepared, &[]) {
            Err(error)
                if self
                    .item
                    .is_none() =>
            {
                let message = error.capitalized_message();
                status_message_plain(
                    command.ui(),
                    self.pins
                        .client(),
                    |line| line.bytes(&message),
                );
                return Ok(());
            }
            result => result?,
        };

        let admission = command
            .clients()
            .admission();
        if let Some(item) = self.item {
            let state = CommandQueues::new(command)
                .item(item)
                .state();
            admission.insert_after(item, cmdq_get_command(list, Some(state)));
        } else {
            admission.append(
                self.pins
                    .client(),
                cmdq_get_command(list, None),
            );
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;
    use std::task::{Context, Poll, Waker};

    use bstr::BStr;
    use soma_client::client_flags::ClientFlags;
    use soma_client::client_view::ClientView;
    use soma_command::parser::entry;
    use soma_command::queue::command_tasks::AdmittedTask;
    use soma_command::queue::executor::Executor;
    use soma_command::queue::queues::cmdq_next;
    use soma_id::model_key::{ClientKey, SessionKey};
    use soma_id::queue_item::QueueFlow;
    use soma_job::job_registry;
    use soma_language::command_id::CommandId;
    use soma_mux::deferred_free::DeferredFree;
    use soma_queue::queue_item::ItemLifecycle;
    use soma_queue::queue_owner::QueueOwner;
    use soma_queue::queue_state::{QueueState, QueueStateFlags};
    use soma_server::client_lifecycle;
    use soma_test_harness::local_runtime;

    use super::*;
    use crate::test_fixtures;
    use crate::test_fixtures::root::{clients, control};
    use crate::test_fixtures::{CommandFixture, IoFixture, mock};

    /// Owns the real command queue, captured control replies and job driver through callback completion.
    struct IfShellScene {
        // The scene and its I/O driver share the fixture, as a role and its driver share the root.
        core: Rc<CommandFixture>,
        driver: IoFixture,
        client: ClientKey,
        session: SessionKey,
    }

    impl IfShellScene {
        fn new() -> Self {
            let core = test_fixtures::test_core();
            test_fixtures::initialize_options(core.mux_borrow());
            let session = clients::session(&core, b"if-shell");
            test_fixtures::link_window(core.server_borrow(), session, 0, b"branches");
            let client = control::queued_client(&core);
            ClientView::new(core.client_borrow(), client).update(|client| {
                client.apply_flags(ClientFlags::CONTROL, ClientFlags::empty());
            });
            let driver = IoFixture::start(Rc::clone(&core)).unwrap();
            Self {
                core,
                driver,
                client,
                session,
            }
        }

        /// Makes the captured client eligible as the background destination, including its status timer.
        fn attach(&self) {
            self.core
                .client_borrow()
                .with_registry_and_clients_mut(|models, clients| {
                    clients
                        .client_mut(self.client)
                        .unwrap()
                        .set_session(models.session(self.session));
                });
            clients::install_status_deadline_orders(&self.core, self.client);
        }

        /// Fires the first item, not append's last item, using the production async registration.
        fn fire(&mut self, text: &[u8]) -> (QueueItemId, Rc<QueueState>, u32) {
            let command = self
                .core
                .command_borrow();
            let state =
                Rc::new(QueueState::new(None, None, QueueStateFlags::CONTROL | QueueStateFlags::NO_HOOKS));
            let list = entry::parse(command, text, None).unwrap();
            command
                .clients()
                .admission()
                .append(Some(self.client), cmdq_get_command(list, Some(Rc::clone(&state))));
            let item = self.first_item();
            let ran = self.drain();
            (item, state, ran)
        }

        fn first_item(&self) -> QueueItemId {
            self.core
                .client_borrow()
                .queue()
                .with_queue(QueueOwner::Client(self.client), |queue| {
                    queue
                        .items()
                        .front()
                        .copied()
                })
                .unwrap()
        }

        fn admitted(&self) -> AdmittedTask {
            self.core
                .command_borrow()
                .command_state()
                .tasks()
                .take_admitted()
                .expect("if-shell task admitted")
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

        /// Publishes completion through the same task store that reports errors and continues the item.
        fn finish(&mut self, mut task: AdmittedTask) -> bool {
            let Poll::Ready(result) = self.poll(&mut task) else {
                panic!("if-shell is still waiting")
            };
            let succeeded = result.is_ok();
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
            succeeded
        }

        fn drain(&mut self) -> u32 {
            cmdq_next(
                self.core
                    .command_borrow(),
                Some(self.client),
                &mut self
                    .driver
                    .io_context(),
            )
        }

        fn replies(&self) -> Vec<Vec<u8>> {
            control::replies(&self.core, self.client)
        }

        fn assert_pins_released(&self) {
            let command = self
                .core
                .command_borrow();
            command
                .command_state()
                .apply_releases(command);
            assert_eq!(
                command
                    .clients()
                    .with_clients(|clients| clients.client_pins(self.client)),
                Some(1)
            );
        }
    }

    #[test]
    fn foreground_waits_for_completion_then_inserts_if_before_group_tail() {
        test_fixtures::in_job_sandbox(
            "flow::if_shell::tests::foreground_waits_for_completion_then_inserts_if_before_group_tail",
            || {
                local_runtime::run_local(|| async {
                    let mut scene = IfShellScene::new();
                    let (item, state, ran) =
                        scene.fire(b"if-shell ':' 'wait-for inner' 'wait-for wrong'; wait-for tail");
                    assert_eq!(ran, 0);
                    assert_eq!(
                        scene
                            .core
                            .client_borrow()
                            .queue()
                            .with_item(item, |item| item.lifecycle()),
                        ItemLifecycle::Waiting
                    );
                    assert_eq!(
                        scene
                            .driver
                            .io_context()
                            .with_jobs(|jobs| jobs
                                .ids()
                                .len()),
                        1,
                        "exec launches immediately"
                    );
                    let mut task = scene.admitted();
                    assert!(
                        scene
                            .poll(&mut task)
                            .is_pending()
                    );
                    assert_eq!(scene.drain(), 0);
                    assert!(test_fixtures::queue_trace(&state).is_empty());
                    let initial = scene.replies();
                    assert_eq!(initial.len(), 2);
                    assert!(initial[0].starts_with(b"%begin "));
                    assert!(initial[1].starts_with(b"%end "));
                    scene
                        .driver
                        .finish_jobs()
                        .await;
                    assert_eq!(
                        scene
                            .core
                            .client_borrow()
                            .queue()
                            .with_item(item, |item| item.lifecycle()),
                        ItemLifecycle::Waiting
                    );
                    assert!(scene.finish(task));
                    assert_eq!(
                        scene
                            .core
                            .client_borrow()
                            .queue()
                            .with_item(item, |item| item.lifecycle()),
                        ItemLifecycle::Fired
                    );
                    assert_eq!(scene.replies(), initial);
                    assert!(
                        test_fixtures::queue_trace(&state).is_empty(),
                        "callback enqueues without executing"
                    );
                    assert_eq!(scene.drain(), 2);
                    assert_eq!(test_fixtures::queue_trace(&state), ["inner", "tail"]);
                    scene.assert_pins_released();
                })
                .unwrap();
            },
        );
    }

    #[test]
    fn nonzero_exit_selects_else_or_nothing_and_continues() {
        test_fixtures::in_job_sandbox(
            "flow::if_shell::tests::nonzero_exit_selects_else_or_nothing_and_continues",
            || {
                local_runtime::run_local(|| async {
                    for (text, expected) in [
                        (
                            b"if-shell 'exit 7' 'wait-for wrong' 'wait-for else'; wait-for tail".as_slice(),
                            vec!["else", "tail"],
                        ),
                        (b"if-shell 'exit 7' 'wait-for wrong'; wait-for tail", vec!["tail"]),
                        (
                            b"if-shell 'kill -TERM $$' 'wait-for wrong' 'wait-for signal'; wait-for tail",
                            vec!["signal", "tail"],
                        ),
                    ] {
                        let mut scene = IfShellScene::new();
                        let (_, state, ran) = scene.fire(text);
                        assert_eq!(ran, 0);
                        scene
                            .driver
                            .finish_jobs()
                            .await;
                        assert!(scene.finish(scene.admitted()));
                        scene.drain();
                        assert_eq!(test_fixtures::queue_trace(&state), expected);
                        scene.assert_pins_released();
                    }
                })
                .unwrap();
            },
        );
    }

    #[test]
    fn background_returns_normal_then_appends_with_fresh_state_to_captured_client() {
        test_fixtures::in_job_sandbox(
            "flow::if_shell::tests::background_returns_normal_then_appends_with_fresh_state_to_captured_client",
            || {
                local_runtime::run_local(|| async {
                    let mut scene = IfShellScene::new();
                    scene.attach();
                    let (_, state, ran) = scene.fire(b"if-shell -b ':' 'wait-for background'; wait-for tail");
                    assert_eq!(ran, 2, "background exec returns Normal so the tail runs immediately");
                    assert_eq!(test_fixtures::queue_trace(&state), ["tail"]);
                    assert_eq!(
                        scene
                            .driver
                            .io_context()
                            .with_jobs(|jobs| jobs
                                .ids()
                                .len()),
                        1
                    );
                    let mut task = scene.admitted();
                    assert!(
                        scene
                            .poll(&mut task)
                            .is_pending()
                    );
                    scene
                        .driver
                        .finish_jobs()
                        .await;
                    assert!(scene.finish(task));
                    let branch = scene.first_item();
                    let branch_state = CommandQueues::new(
                        scene
                            .core
                            .command_borrow(),
                    )
                    .item(branch)
                    .state();
                    assert!(
                        !Rc::ptr_eq(&state, &branch_state),
                        "background does not inherit the original item state"
                    );
                    assert_eq!(scene.drain(), 1);
                    assert_eq!(test_fixtures::queue_trace(&branch_state), ["background"]);
                    assert_eq!(test_fixtures::queue_trace(&state), ["tail"]);
                    scene.assert_pins_released();
                })
                .unwrap();
            },
        );
    }

    #[test]
    fn foreground_parse_error_reports_once_outside_block_and_keeps_group_tail() {
        test_fixtures::in_job_sandbox(
            "flow::if_shell::tests::foreground_parse_error_reports_once_outside_block_and_keeps_group_tail",
            || {
                local_runtime::run_local(|| async {
                    let mut scene = IfShellScene::new();
                    let (_, state, ran) = scene.fire(b"if-shell ':' 'no-such-if-shell-command'; wait-for tail");
                    assert_eq!(ran, 0);
                    let initial = scene.replies();
                    assert_eq!(initial.len(), 2);
                    assert!(initial[1].starts_with(b"%end "));
                    scene
                        .driver
                        .finish_jobs()
                        .await;
                    assert!(!scene.finish(scene.admitted()));
                    let replies = scene.replies();
                    assert_eq!(replies[..2], initial);
                    assert_eq!(replies[2..], [b"unknown command: no-such-if-shell-command".to_vec()]);
                    assert_eq!(scene.drain(), 1);
                    assert_eq!(test_fixtures::queue_trace(&state), ["tail"]);
                    scene.assert_pins_released();
                })
                .unwrap();
            },
        );
    }

    #[test]
    fn background_parse_error_uses_capitalized_status_message() {
        test_fixtures::in_job_sandbox(
            "flow::if_shell::tests::background_parse_error_uses_capitalized_status_message",
            || {
                local_runtime::run_local(|| async {
                    let mut scene = IfShellScene::new();
                    scene.attach();
                    let (_, _, ran) = scene.fire(b"if-shell -b ':' 'no-such-if-shell-command'");
                    assert_eq!(ran, 1);
                    let initial = scene.replies();
                    scene
                        .driver
                        .finish_jobs()
                        .await;
                    assert!(scene.finish(scene.admitted()));
                    assert_eq!(scene.replies(), initial, "callback does not report to the closed control block");
                    scene
                        .core
                        .ui_borrow()
                        .with_client_view(scene.client, |view| {
                            assert_eq!(
                                view.message_string(),
                                Some(BStr::new(b"Unknown command: no-such-if-shell-command"))
                            );
                        })
                        .unwrap();
                    scene.assert_pins_released();
                })
                .unwrap();
            },
        );
    }

    #[test]
    fn failed_launch_reports_once_inside_block_and_prunes_group() {
        local_runtime::run_local(|| async {
            for text in [
                b"if-shell ':' 'wait-for wrong' 'wait-for else'; wait-for pruned".as_slice(),
                b"if-shell -b ':' 'wait-for wrong' 'wait-for else'; wait-for pruned",
            ] {
                let mut scene = IfShellScene::new();
                scene
                    .driver
                    .io_context()
                    .with_jobs(job_registry::job_kill_all);
                let (_, state, _) = scene.fire(text);
                let replies = scene.replies();
                assert_eq!(replies.len(), 3);
                assert!(replies[0].starts_with(b"%begin "));
                assert_eq!(replies[1], b"failed to run command: :");
                assert!(replies[2].starts_with(b"%error "));
                assert_eq!(scene.drain(), 0);
                assert!(test_fixtures::queue_trace(&state).is_empty());
                assert!(
                    scene
                        .core
                        .command_borrow()
                        .command_state()
                        .tasks()
                        .take_admitted()
                        .is_none()
                );
                scene.assert_pins_released();
            }
        })
        .unwrap();
    }

    #[test]
    fn format_only_selects_inline_without_starting_jobs() {
        local_runtime::run_local(|| async {
            for (text, expected) in [
                (b"if-shell -F 1 'wait-for if' 'wait-for wrong'; wait-for tail".as_slice(), vec!["if", "tail"]),
                (b"if-shell -bF '#{==:a,a}' { wait-for block }; wait-for tail", vec!["block", "tail"]),
                (b"if-shell -F 0 'wait-for wrong' 'wait-for else'; wait-for tail", vec!["else", "tail"]),
                (b"if-shell -F '' 'wait-for wrong'; wait-for tail", vec!["tail"]),
                (b"if-shell -F 0 'wait-for wrong'; wait-for tail", vec!["tail"]),
            ] {
                let mut scene = IfShellScene::new();
                let (_, state, ran) = scene.fire(text);
                assert_eq!(ran as usize, expected.len() + 1);
                assert_eq!(test_fixtures::queue_trace(&state), expected);
                assert!(
                    scene
                        .driver
                        .io_context()
                        .with_jobs(|jobs| jobs.is_empty())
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
                scene.assert_pins_released();
            }
        })
        .unwrap();
    }

    #[test]
    fn format_parse_error_is_an_initial_error_reported_once() {
        local_runtime::run_local(|| async {
            let mut scene = IfShellScene::new();
            let (_, state, _) = scene.fire(b"if-shell -F 1 'no-such-if-shell-command'; wait-for pruned");
            let replies = scene.replies();
            assert_eq!(replies.len(), 3);
            assert!(replies[0].starts_with(b"%begin "));
            assert_eq!(replies[1], b"unknown command: no-such-if-shell-command");
            assert!(replies[2].starts_with(b"%error "));
            assert!(test_fixtures::queue_trace(&state).is_empty());
            scene.assert_pins_released();
        })
        .unwrap();
    }

    #[test]
    fn cancelled_job_selects_no_branch_and_continues() {
        test_fixtures::in_job_sandbox(
            "flow::if_shell::tests::cancelled_job_selects_no_branch_and_continues",
            || {
                local_runtime::run_local(|| async {
                    let mut scene = IfShellScene::new();
                    let (_, state, ran) =
                        scene.fire(b"if-shell ':' 'wait-for wrong' 'wait-for else'; wait-for tail");
                    assert_eq!(ran, 0);
                    scene
                        .driver
                        .io_context()
                        .with_jobs(job_registry::job_kill_all);
                    scene
                        .driver
                        .finish_jobs()
                        .await;
                    assert!(scene.finish(scene.admitted()));
                    assert_eq!(scene.drain(), 1);
                    assert_eq!(test_fixtures::queue_trace(&state), ["tail"]);
                    scene.assert_pins_released();
                })
                .unwrap();
            },
        );
    }

    #[test]
    fn cancelled_item_releases_request_and_prepared_pins() {
        test_fixtures::in_job_sandbox(
            "flow::if_shell::tests::cancelled_item_releases_request_and_prepared_pins",
            || {
                local_runtime::run_local(|| async {
                    let mut scene = IfShellScene::new();
                    let (item, _, ran) = scene.fire(b"if-shell ':' 'wait-for wrong' 'wait-for else'");
                    assert_eq!(ran, 0);
                    scene
                        .core
                        .client_borrow()
                        .queue()
                        .continue_item(item);
                    assert_eq!(scene.drain(), 0);
                    assert!(
                        scene
                            .core
                            .command_borrow()
                            .command_state()
                            .tasks()
                            .take_admitted()
                            .is_none()
                    );
                    scene.assert_pins_released();
                    scene
                        .driver
                        .finish_jobs()
                        .await;
                    assert_eq!(scene.drain(), 0, "cancelled future cannot insert a branch after job completion");
                })
                .unwrap();
            },
        );
    }

    // Only preparation witnesses use a synchronous waiter; behavior tests above run the real async handler.
    static PREPARATION_EXECUTOR: Executor = Executor::new(
        |id, command, context| match id {
            CommandId::IfShell => Ok(QueueFlow::Wait),
            _ => mock::command(id, command, context),
        },
        mock::continuation,
        mock::prompt_input,
    );

    /// Three distinct final client pins make request destruction order observable at apply_releases.
    struct RequestReleaseScene {
        // The scene and driver share ownership so the stores outlive the tested request.
        core: Rc<CommandFixture>,
        driver: IoFixture,
        session: SessionKey,
        clients: [ClientKey; 3],
        request: Option<IfShellRequest>,
    }

    impl RequestReleaseScene {
        fn new() -> Self {
            let core = Rc::new(CommandFixture::with_executor(&PREPARATION_EXECUTOR));
            test_fixtures::initialize_options(core.mux_borrow());
            let session = test_fixtures::indexed_session(core.mux_borrow(), b"if-shell-drop", 0, 0);
            test_fixtures::link_window(core.server_borrow(), session, 0, b"branches");
            let driver = IoFixture::start(Rc::clone(&core)).unwrap();
            let client = clients::register_test_client(&core, b"request");
            let mut scene = Self {
                core,
                driver,
                session,
                clients: [client; 3],
                request: None,
            };
            let (mut cmd_if, if_client) = scene.prepared_branch(b"if");
            let (mut cmd_else, else_client) = scene.prepared_branch(b"else");
            let command = scene
                .core
                .command_borrow();
            let pins = CommandPins::retain(command, Some(client), None, b"cmd_if_shell_exec");
            let else_pin = cmd_else
                .take_pin()
                .map(|pin| CommandPins::from_client_pin(command, pin));
            let if_pin = cmd_if
                .take_pin()
                .map(|pin| CommandPins::from_client_pin(command, pin));
            scene.request = Some(IfShellRequest {
                pins,
                _else_pin: else_pin,
                _if_pin: if_pin,
                cmd_else: Some(cmd_else),
                cmd_if,
                item: None,
            });
            scene.clients = [client, else_client, if_client];
            ClientView::new(command.clients(), client).release();
            command
                .clients()
                .with_clients_mut(|clients| assert!(clients.detach_client(client)));
            scene.assert_retained();
            scene
        }

        /// Prepares a real text branch and leaves its parser pin as the client's last reference.
        fn prepared_branch(&mut self, name: &[u8]) -> (Box<PreparedCommand>, ClientKey) {
            let clients = self
                .core
                .client_borrow();
            let command = self
                .core
                .command_borrow();
            let client = clients::register_test_client_with_session(&self.core, name, self.session);
            let list = test_fixtures::catalogue_list(clients, &[b"if-shell", b":", b"wait-for branch"]);
            let item = clients
                .admission()
                .append(Some(client), cmdq_get_command(Rc::clone(&list), None));
            assert_eq!(
                cmdq_next(
                    command,
                    Some(client),
                    &mut self
                        .driver
                        .io_context()
                ),
                0
            );
            let prepared = args_make_commands_prepare(
                command,
                &list.commands()[0],
                item,
                1,
                None,
                /* wait */ false,
                /* expand */ false,
            );
            clients
                .queue()
                .continue_item(item);
            assert_eq!(
                cmdq_next(
                    command,
                    Some(client),
                    &mut self
                        .driver
                        .io_context()
                ),
                0
            );
            clients.with_clients_mut(|clients| assert!(clients.detach_client(client)));
            ClientView::new(clients, client).release();
            (prepared, client)
        }

        fn assert_retained(&self) {
            for client in self.clients {
                assert_eq!(
                    self.core
                        .client_borrow()
                        .with_clients(|clients| clients.client_pins(client)),
                    Some(1)
                );
            }
            let mut cutoff = self
                .core
                .deferred_free_turn_cutoff(64);
            assert_eq!(
                self.core
                    .pop_deferred_free(&mut cutoff),
                None
            );
        }

        /// The trace witnesses final pin releases, not merely dropped request fields.
        fn assert_released_in_c_order(&self) {
            self.assert_retained();
            let command = self
                .core
                .command_borrow();
            command
                .command_state()
                .apply_releases(command);
            let mut cutoff = self
                .core
                .deferred_free_turn_cutoff(64);
            let mut trace = Vec::new();
            while let Some(free) = self
                .core
                .pop_deferred_free(&mut cutoff)
            {
                trace.push(free);
            }
            assert_eq!(
                trace,
                self.clients
                    .map(DeferredFree::Client)
            );
            for client in self.clients {
                assert_eq!(
                    command
                        .clients()
                        .with_clients(|clients| clients.client_pins(client)),
                    Some(0)
                );
                client_lifecycle::free_deferred(command.server(), client);
            }
        }
    }

    #[test]
    fn request_drop_defers_client_else_if_release_without_reentering_root() {
        local_runtime::run_local(|| async {
            let mut scene = RequestReleaseScene::new();
            let request = scene
                .request
                .take()
                .unwrap();
            scene
                .core
                .client_borrow()
                .with_clients(|_| drop(request));
            scene.assert_released_in_c_order();
        })
        .unwrap();
    }

    #[test]
    fn request_completion_releases_client_else_if_at_next_apply_releases() {
        test_fixtures::in_job_sandbox(
            "flow::if_shell::tests::request_completion_releases_client_else_if_at_next_apply_releases",
            || {
                local_runtime::run_local(|| async {
                    let mut scene = RequestReleaseScene::new();
                    let request = scene
                        .request
                        .take()
                        .unwrap();
                    let (request, completion) = request
                        .start(
                            scene
                                .core
                                .command_borrow(),
                            &mut scene
                                .driver
                                .io_context(),
                            JobSpec::new(b"exit 7"),
                        )
                        .unwrap_or_else(|_| panic!("job starts"));
                    let command = scene
                        .core
                        .command_borrow();
                    let tasks = command
                        .command_state()
                        .tasks();
                    tasks.spawn_detached(|task| Box::pin(request.run(task, completion)));
                    let mut task = tasks
                        .take_admitted()
                        .unwrap();
                    assert!(
                        task.task
                            .poll_in(
                                scene
                                    .core
                                    .command_borrow(),
                                &mut scene
                                    .driver
                                    .io_context(),
                                &mut Context::from_waker(Waker::noop())
                            )
                            .is_pending()
                    );
                    scene.assert_retained();
                    scene
                        .driver
                        .finish_jobs()
                        .await;
                    assert!(matches!(
                        task.task
                            .poll_in(
                                scene
                                    .core
                                    .command_borrow(),
                                &mut scene
                                    .driver
                                    .io_context(),
                                &mut Context::from_waker(Waker::noop())
                            ),
                        Poll::Ready(Ok(()))
                    ));
                    tasks.finish(
                        command,
                        &mut scene
                            .driver
                            .io_context(),
                        task.id,
                        Ok(()),
                    );
                    drop(task);
                    // Branch admission owns a separate queue pin; drain it before observing request releases.
                    assert_eq!(
                        cmdq_next(
                            command,
                            Some(scene.clients[0]),
                            &mut scene
                                .driver
                                .io_context()
                        ),
                        1
                    );
                    scene.assert_released_in_c_order();
                })
                .unwrap();
            },
        );
    }

    #[test]
    fn request_failed_launch_releases_client_else_if_without_completion() {
        local_runtime::run_local(|| async {
            let mut scene = RequestReleaseScene::new();
            scene
                .driver
                .io_context()
                .with_jobs(job_registry::job_kill_all);
            let request = scene
                .request
                .take()
                .unwrap();
            assert!(
                request
                    .start(
                        scene
                            .core
                            .command_borrow(),
                        &mut scene
                            .driver
                            .io_context(),
                        JobSpec::new(b":")
                    )
                    .is_err()
            );
            assert!(
                scene
                    .driver
                    .io_context()
                    .with_jobs(|jobs| jobs.is_empty())
            );
            scene.assert_released_in_c_order();
        })
        .unwrap();
    }
}
