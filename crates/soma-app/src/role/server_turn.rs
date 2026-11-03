//! Synchronous server-turn orchestration, ported from upstream `server_loop()`.

use jiff::Timestamp;
use soma_client::client_flags::ClientFlags;
use soma_command::queue::queues;
use soma_config::options::option_owner::OptionOwner;
use soma_control::control_clients::ControlClients;
use soma_handlers::pane_lifecycle;
use soma_id::model_key::ClientKey;
use soma_job::job_registry;
use soma_server::{client_loop, wait_release};

use crate::command_session::CommandSession;
use crate::control_session::ControlSession;
use crate::core::CoreState;
use crate::driver::RoleDriver;
use crate::pane_session::PaneSession;
use crate::phases::{COMMAND, ENDPOINT, TTY};
use crate::tty_session::TtySession;

/// The synchronous stages after a process turn and listener admission.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ServerStage {
    DeferredFrees,
    SampleClock,
    Terminals,
    Jobs,
    Endpoints,
    PaneLifecycle,
    FormatStarts,
    Files,
    Commands,
    Timers,
    ClientMaintenance,
    Control,
    WakeRequests,
    ExitCheck,
}

const SERVER_TURN: [ServerStage; 14] = [
    ServerStage::DeferredFrees,
    ServerStage::SampleClock,
    ServerStage::Terminals,
    ServerStage::Jobs,
    ServerStage::Endpoints,
    ServerStage::PaneLifecycle,
    ServerStage::FormatStarts,
    ServerStage::Files,
    ServerStage::Commands,
    ServerStage::Timers,
    ServerStage::ClientMaintenance,
    ServerStage::Control,
    ServerStage::WakeRequests,
    ServerStage::ExitCheck,
];

/// Owns the frozen work budgets and exit facts that cross one synchronous server turn's stages.
pub(super) struct ServerTurn {
    /// Format starts admitted at turn entry; reentrant requests remain queued for the next turn.
    format_remaining: usize,
    /// File completions admitted at turn entry; later completions cannot extend this turn's pass.
    file_remaining: usize,
    /// Job requests admitted at turn entry, before reclamation or any owner callback can enqueue more.
    job_remaining: usize,
    /// Whether control dispatch needs another turn to finish its client-loop exit handshake.
    control_exit_requested: bool,
    /// The final exit-policy decision, computed only after maintenance and wake requests.
    may_exit: bool,
}

impl ServerTurn {
    /// Runs synchronous server work and decides whether the process role may leave its loop.
    /// Port of `server_loop()`: freezes pending-work counts, reclaims deferred owners, samples the clock,
    /// dispatches I/O owners, drains the endpoint phase and runnable command queues, then performs client/control maintenance.
    /// Returns false while exit policy, sessions, attached/active clients, jobs or pending cleanup require
    /// another turn; otherwise flushes wait channels and returns true. No async wait occurs here.
    pub(super) fn run(core: &CoreState, driver: &mut RoleDriver) -> bool {
        // Step 1: freeze all pending-work counts before reentrant reclamation and owner dispatch.
        let mut turn = Self {
            format_remaining: driver.format_start_turn_cutoff(),
            file_remaining: driver.file_done_turn_cutoff(),
            job_remaining: driver.job_request_turn_cutoff(),
            control_exit_requested: false,
            may_exit: false,
        };

        for stage in SERVER_TURN {
            turn.run_stage(stage, core, driver);
        }

        turn.may_exit
    }

    /// Executes each stage at its original synchronous boundary, carrying only this turn's facts forward.
    fn run_stage(&mut self, stage: ServerStage, core: &CoreState, driver: &mut RoleDriver) {
        match stage {
            ServerStage::DeferredFrees => driver.dispatch_deferred_frees(),
            ServerStage::SampleClock => {
                let now = Timestamp::now().as_second();

                core.turn_clock()
                    .sample(now);
            }
            ServerStage::Terminals => {
                // The TTY pass (upstream: the tty read and write callbacks): terminal reads reach the key decoder, writes
                // acknowledge redraws, and restorations run.
                driver.drain_phase(TTY);
            }
            ServerStage::Jobs => {
                driver.dispatch_job_requests(&mut self.job_remaining);
                driver.dispatch_jobs();
            }
            ServerStage::Endpoints => {
                driver.drain_phase(ENDPOINT);
                driver.answer_control_probes();
            }
            ServerStage::PaneLifecycle => {
                PaneSession::start_all(&driver.root());

                pane_lifecycle::dispatch_lifecycle(core.command_borrow(), &mut driver.io_context());
            }
            ServerStage::FormatStarts => driver.dispatch_format_starts(&mut self.format_remaining),
            ServerStage::Files => driver.dispatch_file_work(&mut self.file_remaining),
            ServerStage::Commands => {
                // Step 2: resume admitted commands before draining global then eligible client queues.
                CommandSession::admit_all(&driver.root());
                driver.drain_phase(COMMAND);

                Self::drain_command_queues(core, driver);
            }
            ServerStage::Timers => {
                // Step 3: deadline, client and control effects retain their established turn order. Upstream runs timer
                // callbacks before `server_loop()` drains the queues; deadlines dispatch after the drain here, so the commands
                // they queue or continue drain again before client maintenance instead of waiting for an unrelated wakeup.
                // Timer-woken command tasks stay in COMMAND until the next turn, never in this second queue drain.
                if driver.dispatch_client_deadlines() != 0 {
                    Self::drain_command_queues(core, driver);
                }
            }
            ServerStage::ClientMaintenance => {
                client_loop::server_client_loop(core.server_borrow());

                // Terminals the client loop started or stopped get their tasks now; spawning them wakes the next turn.
                TtySession::start_all(&driver.root());
                PaneSession::start_all(&driver.root());

                pane_lifecycle::dispatch_lifecycle(core.command_borrow(), &mut driver.io_context());
            }
            ServerStage::Control => {
                ControlSession::start_all(&driver.root());

                self.control_exit_requested = ControlClients::new(core.control_borrow()).dispatch();
            }
            ServerStage::WakeRequests => {
                // An exit requested by that dispatch (stdin EOF) completes only in the client loop's exit check, which upstream
                // reaches through the next `server_loop()`; nothing else may wake this server, so ask for that turn.
                let has_pending_work = self.control_exit_requested
                    || driver.has_pending_file_done()
                    || driver.has_pending_format_start()
                    || driver.has_pending_job_request();

                if has_pending_work {
                    driver
                        .io_context()
                        .request_core_turn();
                }
            }
            ServerStage::ExitCheck => {
                // Step 4: exit policy is evaluated only after all maintenance and pending-work wakeups.
                self.may_exit = Self::server_should_exit(core, driver);
            }
        }
    }

    /// Runs the global queue, then each identified or dead client's queue, until a pass makes no progress.
    /// Port of `server_loop()`'s `cmdq_next()` loop; unidentified clients keep their items for a later turn.
    fn drain_command_queues(core: &CoreState, driver: &mut RoleDriver) {
        loop {
            let mut items = queues::cmdq_next(core.command_borrow(), None, &mut driver.io_context());
            let clients = Self::command_clients(core);

            for key in clients {
                let can_run = core
                    .client_borrow()
                    .with_clients(|clients| {
                        let Some(client) = clients.client(key) else {
                            return false;
                        };

                        client
                            .flags()
                            .contains(ClientFlags::DEAD)
                            || client
                                .flags()
                                .contains(ClientFlags::IDENTIFIED)
                    });

                if can_run {
                    items += queues::cmdq_next(core.command_borrow(), Some(key), &mut driver.io_context());
                }
            }

            if items == 0 {
                break;
            }
        }
    }

    /// Snapshots active clients followed by retained dead clients whose queues still need draining.
    /// # Panics
    /// Storage iteration must yield valid client keys until its read borrow ends.
    fn command_clients(core: &CoreState) -> Vec<ClientKey> {
        core.client_borrow()
            .with_clients(|clients| {
                let mut keys = clients.client_keys();

                keys.extend(
                    clients
                        .client_storage_keys()
                        .filter(|key| {
                            let client = clients
                                .client(*key)
                                .expect("stored client exists");
                            client
                                .flags()
                                .contains(ClientFlags::DEAD)
                                && clients
                                    .active_client(*key)
                                    .is_none()
                        }),
                );

                keys
            })
    }

    /// Port of `server_loop()`'s exit policy; wait-channel flush occurs only after sessions/attachments permit exit.
    /// True permits role exit; false requires another turn, including pending cleanup and live jobs.
    /// # Panics
    /// Active traversal keys must name retained clients during the attachment snapshot.
    fn server_should_exit(core: &CoreState, driver: &mut RoleDriver) -> bool {
        let should_exit_when_empty = core
            .options(OptionOwner::Global)
            .number(b"exit-empty")
            != 0;
        let should_exit_when_unattached = core
            .options(OptionOwner::Global)
            .number(b"exit-unattached")
            != 0;
        let server_state = core
            .server_borrow()
            .state();
        let is_exit_requested = server_state
            .exit_requested()
            .get();
        if !should_exit_when_empty && !is_exit_requested {
            return false;
        }

        let has_sessions = core
            .mux_borrow()
            .with_registry(|registry| {
                registry
                    .first_session_key()
                    .is_some()
            });
        if !should_exit_when_unattached && has_sessions {
            return false;
        }

        let has_attached_clients = core
            .client_borrow()
            .with_clients(|clients| {
                clients
                    .client_keys()
                    .into_iter()
                    .any(|key| {
                        let client = clients
                            .client(key)
                            .expect("active client disappeared");
                        client
                            .session_key()
                            .is_some()
                    })
            });
        if has_attached_clients {
            return false;
        }

        wait_release::flush(core.server_borrow());

        if core
            .client_borrow()
            .with_clients(|clients| clients.has_active_clients())
        {
            return false;
        }

        if driver
            .io_context()
            .with_jobs(|jobs| job_registry::job_still_running(jobs))
            != 0
        {
            return false;
        }

        let has_pending_work = driver.has_pending_file_done()
            || driver.has_pending_format_start()
            || driver.has_pending_job_request();
        if has_pending_work {
            return false;
        }

        if driver.has_deferred_frees() {
            return false;
        }

        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::test_support;
    use crate::test_fixtures::clients;
    use crate::{driver, test_fixtures};

    #[test]
    fn server_turn_stage_order_is_frozen() {
        assert_eq!(
            SERVER_TURN,
            [
                ServerStage::DeferredFrees,
                ServerStage::SampleClock,
                ServerStage::Terminals,
                ServerStage::Jobs,
                ServerStage::Endpoints,
                ServerStage::PaneLifecycle,
                ServerStage::FormatStarts,
                ServerStage::Files,
                ServerStage::Commands,
                ServerStage::Timers,
                ServerStage::ClientMaintenance,
                ServerStage::Control,
                ServerStage::WakeRequests,
                ServerStage::ExitCheck,
            ],
        );
    }

    #[test]
    fn exit_empty_allows_exit_only_without_a_session() {
        driver::run_role(|| async {
            let owner = test_support::test_core();
            let core = owner.shared_state();

            test_fixtures::initialize_options(core.mux_borrow());

            let globals = core
                .mux_borrow()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_number(b"exit-empty", 1);
            globals
                .global_options()
                .borrow_mut()
                .set_number(b"exit-unattached", 0);

            let mut driver = RoleDriver::start(owner).unwrap();

            assert!(ServerTurn::run(&core, &mut driver), "a clientless empty server should exit");

            clients::session(&core, b"retained-session");

            assert!(!ServerTurn::run(&core, &mut driver), "a session must keep the empty-exit server alive");

            driver.shutdown();
        })
        .unwrap();
    }
}
