use std::time::Duration;

use bstr::BString;
use soma_client::client_view::server_client_get_cwd;
use soma_command::args::prepared_command_state::{args_make_commands_prepare, commands, release_prepared};
use soma_command::command_borrow::CommandBorrow;
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::cmd_cx::CmdCx;
use soma_command::queue::command_pins::CommandPins;
use soma_command::queue::command_timers::TimerWait;
use soma_command::queue::executor::{CmdAsync, CommandResult};
use soma_command::queue::queues::CommandQueues;
use soma_command::queue::task_cx::TaskCx;
use soma_error::error::{CommandError, Message, ProcessError, Result};
use soma_format::format_tree::FormatTree;
use soma_id::model_key::SessionKey;
use soma_id::pane_id::PaneId;
use soma_id::queue_item::QueueItemId;
use soma_interaction::mode::entry::ModeEntry;
use soma_job::job::{JobFlags, JobNotifications};
use soma_job::job_completion::{JobCompletion, JobOutcome};
use soma_mux::target_navigator::SessionChoice;
use soma_queue::prepared_command::PreparedCommand;
use soma_queue::queue_item_batch::cmdq_get_command;
use soma_server::job_launch::JobSpec;
use soma_server::server_io::ServerIo;
use soma_text::c_string::c_string_bytes;
use soma_text::float::parse_c_float;
use soma_ui::mode::copy::mode::{WINDOW_VIEW_MODE, window_copy_add};
use soma_ui::mode::modes::Modes;
use soma_ui::status::status_line::status_message_plain;

/// Builds run-shell's exec, timer and job-completion flow in its command task.
pub(crate) const RUN_SHELL: CmdAsync = |cx| Box::pin(run_shell(cx));

/// Captures the request inside the initial control block; background work owns no queue item.
async fn run_shell(cx: CmdCx) -> CommandResult {
    // Step 1: C samples the deadline and retains the destinations before returning from exec.
    let Some((request, timer)) = cx
        .step(RunShellRequest::prepare)
        .await?
    else {
        return Ok(());
    };

    // Step 2: background work outlives the item; the foreground item waits for timer, job and print.
    if request
        .item
        .is_none()
    {
        cx.task()
            .step(move |command, _| {
                command
                    .command_state()
                    .tasks()
                    .spawn_detached(move |task| Box::pin(request.run(task, timer)));
            })
            .await;
        return Ok(());
    }

    request
        .run(
            cx.task()
                .clone(),
            timer,
        )
        .await
}

/// Owns one delayed request, including every pin needed while role state is not borrowed.
struct RunShellRequest {
    command: Option<BString>,
    prepared: Option<Box<PreparedCommand>>,
    _prepared_pin: Option<CommandPins>,
    cwd: BString,
    item: Option<QueueItemId>,
    session: Option<SessionKey>,
    pane: Option<PaneId>,
    flags: JobFlags,
    pins: CommandPins,
}

/// Ports `cmd_run_shell_print()` from `cmd-run-shell.c`.
/// Prints a NUL-terminated output line to the selected pane's view mode, the waiting queue, or a
/// fallback pane; silently discards output when no destination exists.
fn cmd_run_shell_print(command: CommandBorrow<'_>, request: &RunShellRequest, message: &[u8]) {
    let mux = command.mux();
    let message = c_string_bytes(message);
    let pane = request.pane;
    let item = request.item;
    let client = request
        .pins
        .client();

    let mut pane = mux.with_registry_mut(|registry| pane.and_then(|id| registry.pane_key_by_id(id)));
    if pane.is_none() {
        if let Some(item) = item {
            CommandQueues::new(command)
                .item(item)
                .print_data(message);
            return;
        }

        pane = command
            .clients()
            .with_registry_and_clients(|models, clients| {
                let client = client?;
                clients
                    .client_current_window(models, client)?
                    .active_key()
            });

        if pane.is_none() {
            pane = mux.with_registry_mut(|registry| {
                registry
                    .targets()
                    .default_target(SessionChoice::MostRecent)?
                    .pane
            });
        }
    }

    let Some(pane) = pane else { return };
    let is_view_mode_active = Modes::new(command.ui()).is_current(pane, &WINDOW_VIEW_MODE);
    if !is_view_mode_active {
        ModeEntry::new(command).set_pane(pane, None, &WINDOW_VIEW_MODE, None, None, None);
    }

    window_copy_add(command.ui(), pane, /* is_output */ true, |line| line.bytes(message));
}

impl RunShellRequest {
    /// Captures exec's owned values and registers even a zero delay for later timer dispatch.
    fn prepare(ctx: &mut CmdCtx<'_, '_>) -> Result<Option<(Self, TimerWait)>> {
        // Step 1: validate delay syntax before taking deadline order or retaining any owners.
        let command = ctx.command();
        let arguments = command.args();
        let command_pack = ctx.command_borrow();
        let mux = command_pack.mux();
        let clients = command_pack.clients();
        let target = *ctx.target();
        let is_foreground = arguments.flag_count(b'b') == 0;

        // Without `-d` and without a command there is nothing to do; a bad `-d` fails before anything is retained.
        let delay = arguments.get(b'd');
        if delay.is_none() && arguments.count() == 0 {
            return Ok(None);
        }
        let start_delay = match delay {
            None => Duration::ZERO,
            Some(delay) => {
                let Some(seconds_fraction) = parse_c_float(c_string_bytes(delay)) else {
                    return Err(CommandError::ArgumentsDelayInvalid {
                        value: BString::from(delay),
                    }
                    .into());
                };
                // C casts the delay to time_t, then takes the remaining microseconds; both truncate toward zero.
                // A negative total becomes an immediate deadline.
                let seconds = seconds_fraction as i64;
                let microseconds = ((seconds_fraction - seconds as f64) * f64::from(1_000_000u32)) as i64;
                let total_microseconds = (i128::from(seconds) * 1_000_000 + i128::from(microseconds)).max(0);
                let total_microseconds = u64::try_from(total_microseconds)
                    .unwrap_or_else(|_| soma_log::fatalx!("run-shell delay too large"));
                Duration::from_micros(total_microseconds)
            }
        };
        let deadline_order = command_pack
            .command_timers()
            .new_order();

        // Step 2: prepare shell text or tmux commands before selecting and retaining their destinations.
        let mut shell_command = None;
        let mut prepared = None;
        if arguments.flag_count(b'C') == 0 {
            // Arguments after the command become the formats #{1}, #{2}, … of its expansion. No command word means
            // a delay-only request.
            shell_command = arguments
                .string(0)
                .map(|shell_command| {
                    let mut tree = FormatTree::from_target(command_pack.formats(), ctx.item_id());
                    for index in 1..arguments.count() {
                        let argument = arguments
                            .string(index)
                            .expect("argument index is in range");
                        tree.add(
                            index
                                .to_string()
                                .as_bytes(),
                            |value| value.bytes(argument),
                        );
                    }
                    tree.expand(shell_command)
                });
        } else {
            prepared = Some(args_make_commands_prepare(
                command_pack,
                command,
                ctx.item_id(),
                0,
                None,
                is_foreground,
                /* expand */ true,
            ));
        }

        let pane = if arguments.flag_count(b't') != 0 {
            mux.with_registry(|registry| {
                let pane = registry.pane(target.pane_key()?)?;
                Some(pane.id())
            })
        } else {
            None
        };
        let client = if is_foreground {
            ctx.client_key()
        } else {
            ctx.target_client_key()
        };

        let cwd = if let Some(cwd) = arguments.get(b'c') {
            FormatTree::from_target(command_pack.formats(), ctx.item_id()).expand(cwd)
        } else {
            server_client_get_cwd(clients, ctx.client_key(), target.session_key())
        };
        let mut flags = if is_foreground {
            JobFlags::empty()
        } else {
            JobFlags::NOWAIT
        };
        if arguments.flag_count(b'E') != 0 {
            flags |= JobFlags::SHOWSTDERR;
        }

        let pins = CommandPins::retain(command_pack, client, target.session_key(), b"cmd_run_shell_exec");
        // Prepared text retains a separate parser client; cancellation must release that pin too.
        let prepared_pin = prepared
            .as_mut()
            .and_then(|prepared| prepared.take_pin())
            .map(|pin| CommandPins::from_client_pin(command_pack, pin));

        // Step 3: the owned timer is ready only after the role dispatches its record.
        let request = Self {
            command: shell_command,
            prepared,
            _prepared_pin: prepared_pin,
            cwd,
            item: is_foreground.then_some(ctx.item_id()),
            session: target.session_key(),
            pane,
            flags,
            pins,
        };
        let timers = command_pack.command_timers();
        let timer = timers.sleep(deadline_order, timers.now() + start_delay);

        Ok(Some((request, timer)))
    }
}

impl RunShellRequest {
    /// Runs the timer body and callback in order; only owned values cross the two waits.
    async fn run(mut self, task: TaskCx, timer: TimerWait) -> CommandResult {
        // Step 1: even delay zero starts after timer dispatch, not during the initial poll.
        timer.await;

        let (request, completion) = task
            .step(move |command, io| {
                let is_prepared = self
                    .prepared
                    .is_some();
                let completion = self.start(command, io);
                if self
                    .item
                    .is_none()
                    && let Err(error) = completion
                {
                    let message = if is_prepared {
                        error.capitalized_message()
                    } else {
                        error.message()
                    };
                    status_message_plain(
                        command.ui(),
                        self.pins
                            .client(),
                        |line| line.bytes(&message),
                    );
                    return (self, Ok(None));
                }
                (self, completion)
            })
            .await;
        let Some(completion) = completion? else { return Ok(()) };

        // Step 2: the job pass publishes only after output EOF and child reaping have both arrived.
        let outcome = completion.await;

        task.step(move |command, _| {
            if let JobOutcome::Finished {
                output,
                status,
            } = outcome
            {
                request.complete(command, &output, status);
            }
        })
        .await;

        Ok(())
    }

    /// Starts the shell or inserts prepared commands; the executor reports foreground errors outside the block.
    fn start(&mut self, command: CommandBorrow<'_>, io: &mut ServerIo<'_>) -> Result<Option<JobCompletion>> {
        if let Some(mut prepared) = self
            .prepared
            .take()
        {
            let result = commands(command, &mut prepared, &[]);
            release_prepared(command, prepared);
            let list = result?;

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
            return Ok(None);
        }

        let Some(shell_command) = &self.command else {
            return Ok(None);
        };
        let job = io.run_job(
            command.server(),
            JobSpec {
                session: self.session,
                cwd: Some(&self.cwd),
                flags: self.flags,
                ..JobSpec::new(shell_command)
            },
            JobNotifications::default(),
        );
        let Some(job) = job else {
            return Err(ProcessError::JobNotStarted {
                command: shell_command.clone(),
            }
            .into());
        };

        let completion = io
            .with_jobs(|jobs| jobs.await_completion(job))
            .expect("a newly launched run-shell job has no other completion waiter");
        Ok(Some(completion))
    }

    /// Prints completed output and raw wait status, before the executor continues the foreground item.
    fn complete(&self, command: CommandBorrow<'_>, output: &[u8], wait_status_bits: i32) {
        let clients = command.clients();
        let shell_command = self
            .command
            .as_ref()
            .expect("a completed shell job has a command");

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
            cmd_run_shell_print(command, self, line);
        }

        let mut retcode = 0;
        if wait_status_bits & 0x7f == 0 {
            retcode = (wait_status_bits & 0xff00) >> 8;
            if retcode != 0 {
                let mut message = Vec::new();
                message.extend_from_slice(b"'");
                message.extend_from_slice(shell_command);
                message.extend_from_slice(b"' returned ");
                message.extend_from_slice(
                    retcode
                        .to_string()
                        .as_bytes(),
                );
                cmd_run_shell_print(command, self, &message);
            }
        } else if ((wait_status_bits & 0x7f) + 1) as i8 as i32 >> 1 > 0 {
            retcode = wait_status_bits & 0x7f;
            let mut message = Vec::new();
            message.extend_from_slice(b"'");
            message.extend_from_slice(shell_command);
            message.extend_from_slice(b"' terminated by signal ");
            message.extend_from_slice(
                retcode
                    .to_string()
                    .as_bytes(),
            );
            cmd_run_shell_print(command, self, &message);
            retcode += 128;
        }

        if let Some(item) = self.item {
            let item_client = CommandQueues::new(command)
                .item(item)
                .client_key();
            if let Some(client) = item_client {
                clients.with_clients_mut(|clients| {
                    let client = clients
                        .client_mut(client)
                        .expect("queued client is retained");
                    if client
                        .session_key()
                        .is_none()
                    {
                        client.set_exit_status(retcode);
                    }
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;
    use std::task::{Context, Poll, Waker};

    use soma_client::client_flags::ClientFlags;
    use soma_client::client_view::ClientView;
    use soma_client::exit_reply::ExitReply;
    use soma_command::parser::entry;
    use soma_command::queue::command_tasks::AdmittedTask;
    use soma_command::queue::queues::cmdq_next;
    use soma_id::model_key::{ClientKey, PaneKey};
    use soma_job::job_registry;
    use soma_mux::session::sessions::Sessions;
    use soma_queue::queue_item::ItemLifecycle;
    use soma_queue::queue_owner::QueueOwner;
    use soma_queue::queue_state::{QueueState, QueueStateFlags};
    use soma_test_harness::local_runtime;

    use super::*;
    use crate::test_fixtures;
    use crate::test_fixtures::root::{clients, control};
    use crate::test_fixtures::{CommandFixture, IoFixture};

    /// Owns a real queue, captured control output and job driver without borrowing across task polls.
    struct RunShellScene {
        core: Rc<CommandFixture>,
        driver: IoFixture,
        client: ClientKey,
        session: SessionKey,
        pane: PaneKey,
    }

    impl RunShellScene {
        fn new() -> Self {
            let core = test_fixtures::test_core();
            test_fixtures::initialize_options(core.mux_borrow());
            let session = clients::session(&core, b"run-shell");
            let link = test_fixtures::link_window(core.server_borrow(), session, 0, b"output");
            let pane = core
                .mux_borrow()
                .with_registry(|models| {
                    models
                        .targets()
                        .winlink_target(link)
                        .pane
                        .unwrap()
                });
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
                pane,
            }
        }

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
            let item = command
                .clients()
                .queue()
                .with_queue(QueueOwner::Client(self.client), |queue| {
                    queue
                        .items()
                        .front()
                        .copied()
                })
                .unwrap();
            let ran = cmdq_next(
                command,
                Some(self.client),
                &mut self
                    .driver
                    .io_context(),
            );
            (item, state, ran)
        }

        fn admitted(&self) -> AdmittedTask {
            self.core
                .command_borrow()
                .command_state()
                .tasks()
                .take_admitted()
                .expect("run-shell task admitted")
        }

        fn dispatch_timer(&self) {
            let timers = self
                .core
                .command_borrow()
                .command_timers();
            let records = timers
                .table()
                .records();
            let cutoff = records
                .borrow()
                .revision_cutoff();
            let due = records
                .borrow_mut()
                .pop_due(timers.now(), cutoff)
                .expect("zero-delay timer is due");
            timers.fire(due.owner);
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

        fn finish(&mut self, mut task: AdmittedTask) -> bool {
            let Poll::Ready(result) = self.poll(&mut task) else {
                panic!("run-shell is still waiting")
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

        /// Final client/session release is observable without opening either domain's private counters.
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
            command
                .clients()
                .with_clients_mut(|clients| assert!(clients.detach_client(self.client)));
            ClientView::new(command.clients(), self.client).release();
            assert_eq!(
                command
                    .clients()
                    .with_clients(|clients| clients.client_pins(self.client)),
                Some(0)
            );
            assert!(
                Sessions::new(command.mux())
                    .take_reclaimable_session(self.session)
                    .is_some()
            );
        }
    }

    #[test]
    fn delay_zero_starts_only_after_timer_dispatch_and_sets_unattached_exit_status() {
        test_fixtures::in_job_sandbox(
            "flow::run_shell::run_shell::tests::delay_zero_starts_only_after_timer_dispatch_and_sets_unattached_exit_status",
            || {
                local_runtime::run_local(|| async {
                    let mut scene = RunShellScene::new();
                    let (item, _, ran) = scene.fire(b"run-shell -d 0 -c / 'printf \"line\\ntail\"; exit 7'");
                    assert_eq!(ran, 0);
                    assert_eq!(
                        scene
                            .core
                            .client_borrow()
                            .queue()
                            .with_item(item, |item| item.lifecycle()),
                        ItemLifecycle::Waiting
                    );
                    assert!(
                        scene
                            .driver
                            .io_context()
                            .with_jobs(|jobs| jobs.is_empty())
                    );
                    let initial = scene.replies();
                    assert!(initial[0].starts_with(b"%begin "));
                    assert!(initial[1].starts_with(b"%end "));
                    let mut task = scene.admitted();
                    assert!(
                        scene
                            .poll(&mut task)
                            .is_pending()
                    );
                    assert!(
                        scene
                            .driver
                            .io_context()
                            .with_jobs(|jobs| jobs.is_empty())
                    );
                    scene.dispatch_timer();
                    assert!(
                        scene
                            .driver
                            .io_context()
                            .with_jobs(|jobs| jobs.is_empty()),
                        "dispatch only wakes the task"
                    );
                    assert!(
                        scene
                            .poll(&mut task)
                            .is_pending()
                    );
                    assert_eq!(
                        scene
                            .driver
                            .io_context()
                            .with_jobs(|jobs| jobs
                                .ids()
                                .len()),
                        1
                    );
                    scene
                        .driver
                        .finish_jobs()
                        .await;
                    assert!(scene.finish(task));
                    let replies = scene.replies();
                    assert_eq!(replies[..2], initial);
                    assert_eq!(&replies[2..4], [b"line".to_vec(), b"tail".to_vec()]);
                    assert!(replies[4].ends_with(b"' returned 7"));
                    scene
                        .core
                        .client_borrow()
                        .with_clients(|clients| {
                            assert_eq!(
                                clients
                                    .client(scene.client)
                                    .unwrap()
                                    .exit_reply(),
                                &ExitReply::Exit {
                                    status: 7,
                                    message: None
                                }
                            );
                        });
                    scene.drain();
                    scene.assert_pins_released();
                })
                .unwrap();
            },
        );
    }

    #[test]
    fn background_returns_normal_and_prints_to_fallback_pane() {
        test_fixtures::in_job_sandbox(
            "flow::run_shell::run_shell::tests::background_returns_normal_and_prints_to_fallback_pane",
            || {
                local_runtime::run_local(|| async {
                    let mut scene = RunShellScene::new();
                    let (_, _, ran) = scene.fire(b"run-shell -b -c / 'printf background'");
                    assert_eq!(ran, 1, "-b returns Normal rather than blocking its item");
                    let mut task = scene.admitted();
                    assert!(
                        scene
                            .poll(&mut task)
                            .is_pending()
                    );
                    assert!(
                        scene
                            .driver
                            .io_context()
                            .with_jobs(|jobs| jobs.is_empty())
                    );
                    scene.dispatch_timer();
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
                    let ui = scene
                        .core
                        .ui_borrow();
                    let mode = ui
                        .with_pane_ui(scene.pane, |ui| {
                            ui.current_mode_id()
                                .unwrap()
                        })
                        .unwrap();
                    let screen = ui
                        .with_pane_ui(scene.pane, |ui| ui.copy_mode_backing(mode))
                        .flatten()
                        .unwrap();
                    assert_eq!(
                        screen
                            .grid()
                            .line_text(0),
                        Some(BString::from("background"))
                    );
                    assert_eq!(
                        scene
                            .replies()
                            .len(),
                        2,
                        "background output belongs to the pane, not the old item"
                    );
                    scene.assert_pins_released();
                })
                .unwrap();
            },
        );
    }

    #[test]
    fn prepared_parse_failure_reports_outside_block_without_pruning_group() {
        local_runtime::run_local(|| async {
            let mut scene = RunShellScene::new();
            let (_, state, ran) =
                scene.fire(b"run-shell -C -d 0 'no-such-run-shell-command'; wait-for -L later");
            assert_eq!(ran, 0);
            let initial = scene.replies();
            assert_eq!(initial.len(), 2);
            assert!(initial[1].starts_with(b"%end "));
            scene.dispatch_timer();
            assert!(!scene.finish(scene.admitted()));
            let replies = scene.replies();
            assert_eq!(replies[..2], initial);
            assert_eq!(replies.len(), 3);
            assert!(
                replies[2]
                    .windows(b"unknown command".len())
                    .any(|word| word == b"unknown command")
            );
            assert_eq!(test_fixtures::recorded_runs(&state, b"later"), 0);
            assert_eq!(scene.drain(), 1);
            assert_eq!(test_fixtures::recorded_runs(&state, b"later"), 1);
            scene.assert_pins_released();
        })
        .unwrap();
    }

    #[test]
    fn prepared_commands_insert_before_later_group_commands_after_the_delay() {
        local_runtime::run_local(|| async {
            let mut scene = RunShellScene::new();
            let (_, state, ran) = scene.fire(b"run-shell -C -d 0 'wait-for inner'; wait-for tail");
            assert_eq!(ran, 0);
            assert!(test_fixtures::queue_trace(&state).is_empty());
            scene.dispatch_timer();
            assert!(scene.finish(scene.admitted()));
            assert!(test_fixtures::queue_trace(&state).is_empty(), "enqueue does not execute inline");
            assert_eq!(scene.drain(), 2);
            assert_eq!(test_fixtures::queue_trace(&state), ["inner", "tail"]);
            assert!(
                scene
                    .driver
                    .io_context()
                    .with_jobs(|jobs| jobs.is_empty())
            );
            scene.assert_pins_released();
        })
        .unwrap();
    }

    #[test]
    fn delay_without_a_command_waits_for_dispatch_without_starting_a_job() {
        local_runtime::run_local(|| async {
            let mut scene = RunShellScene::new();
            let (_, _, ran) = scene.fire(b"run-shell -d 0");
            assert_eq!(ran, 0);
            let mut task = scene.admitted();
            assert!(
                scene
                    .poll(&mut task)
                    .is_pending()
            );
            scene.dispatch_timer();
            assert!(scene.finish(task));
            assert!(
                scene
                    .driver
                    .io_context()
                    .with_jobs(|jobs| jobs.is_empty())
            );
            scene.drain();
            scene.assert_pins_released();
        })
        .unwrap();
    }

    #[test]
    fn invalid_delay_is_an_initial_error_reported_once() {
        local_runtime::run_local(|| async {
            let mut scene = RunShellScene::new();
            let (_, state, _) = scene.fire(b"run-shell -d invalid ':'; wait-for -L pruned");
            let replies = scene.replies();
            assert_eq!(replies.len(), 3);
            assert!(replies[0].starts_with(b"%begin "));
            assert_eq!(replies[1], b"invalid delay time: invalid");
            assert!(replies[2].starts_with(b"%error "));
            assert_eq!(test_fixtures::recorded_runs(&state, b"pruned"), 0);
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

    mod release_witnesses {
        use super::{ItemLifecycle, RunShellScene, Sessions, job_registry, local_runtime, test_fixtures};

        #[derive(Clone, Copy)]
        enum ReleasePath {
            Complete,
            Cancel,
            FailedLaunch,
            Shutdown,
        }

        #[test]
        fn release_witness_normal_completion() {
            release_witness("release_witness_normal_completion", ReleasePath::Complete);
        }

        #[test]
        fn release_witness_cancellation() {
            release_witness("release_witness_cancellation", ReleasePath::Cancel);
        }

        #[test]
        fn release_witness_failed_launch() {
            release_witness("release_witness_failed_launch", ReleasePath::FailedLaunch);
        }

        #[test]
        fn release_witness_shutdown() {
            release_witness("release_witness_shutdown", ReleasePath::Shutdown);
        }

        /// Pin witnesses follow completion, item cancellation, failed admission and shutdown cancellation.
        fn release_witness(name: &str, path: ReleasePath) {
            let test = format!("flow::run_shell::run_shell::tests::release_witnesses::{name}");
            test_fixtures::in_job_sandbox(&test, || {
                local_runtime::run_local(|| async {
                    let mut scene = RunShellScene::new();
                    let text: &[u8] = if matches!(path, ReleasePath::Cancel) {
                        b"run-shell -C -d 0 'display-message cancelled'".as_slice()
                    } else if matches!(path, ReleasePath::Shutdown) {
                        b"run-shell -d 0 -c / 'exec sleep 30'"
                    } else {
                        b"run-shell -d 0 -c / ':'"
                    };
                    let (item, _, ran) = scene.fire(text);
                    assert_eq!(ran, 0);
                    assert!(
                        Sessions::new(
                            scene
                                .core
                                .mux_borrow()
                        )
                        .take_reclaimable_session(scene.session)
                        .is_none()
                    );
                    if matches!(path, ReleasePath::Cancel) {
                        // Removing the waiting item drops its not-yet-admitted future, including the parser pin.
                        scene
                            .core
                            .client_borrow()
                            .queue()
                            .continue_item(item);
                        scene.drain();
                        assert!(
                            scene
                                .core
                                .command_borrow()
                                .command_state()
                                .tasks()
                                .take_admitted()
                                .is_none()
                        );
                        scene.dispatch_timer();
                        assert!(
                            scene
                                .driver
                                .io_context()
                                .with_jobs(|jobs| jobs.is_empty())
                        );
                    } else {
                        let mut task = scene.admitted();
                        if matches!(path, ReleasePath::FailedLaunch) {
                            scene
                                .driver
                                .io_context()
                                .with_jobs(job_registry::job_kill_all);
                        }
                        scene.dispatch_timer();
                        if matches!(path, ReleasePath::FailedLaunch) {
                            assert!(!scene.finish(task));
                            assert!(
                                scene
                                    .replies()
                                    .last()
                                    .unwrap()
                                    .starts_with(b"failed to run command:")
                            );
                        } else {
                            assert!(
                                scene
                                    .poll(&mut task)
                                    .is_pending()
                            );
                            if matches!(path, ReleasePath::Shutdown) {
                                scene
                                    .core
                                    .begin_shutdown();
                                scene
                                    .driver
                                    .io_context()
                                    .with_jobs(job_registry::job_kill_all);
                            }
                            scene
                                .driver
                                .finish_jobs()
                                .await;
                            assert!(scene.finish(task));
                        }
                        assert_eq!(
                            scene
                                .core
                                .client_borrow()
                                .queue()
                                .with_item(item, |item| item.lifecycle()),
                            ItemLifecycle::Fired
                        );
                        scene.drain();
                    }
                    scene.assert_pins_released();
                })
                .unwrap();
            });
        }
    }
}
