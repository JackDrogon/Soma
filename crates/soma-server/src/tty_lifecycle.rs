use std::rc::Rc;

use soma_client::client_view::ClientView;
use soma_kernel::model_key::ClientKey;
use soma_runtime::flow::data_entry_sender::DataEntrySender;
use soma_runtime::flow::resource_flow_producer::ResourceFlowProducer;
use soma_runtime::flow::transport_progress::TransportProgress;
use soma_runtime::flow::write_protocol::ResourceEpoch;
use soma_runtime::identity::ResourceId;
use soma_runtime::io_resources::io_resources::IoResources;
use soma_runtime::io_resources::lifecycle::{QuiesceIntent, QuiesceOutcome, ResourceLifecycle};
use soma_tty::client_tty::tty_driver::{TtyDriveOutcome, TtyDriver, TtyTransport};
use soma_tty::client_tty::tty_native::TtyNativeLifecycle;
use soma_tty::driver::terminal_modes::set_nonblocking;
use soma_tty::driver::tty_restore::TtyRestore;
use soma_tty::driver::tty_transport::{TtyEventSender, TtyOutputSender, tty_output_channel};
use tokio::sync::watch;

use super::server_borrow::ServerBorrow;
use crate::{client_appearance, client_terminal};

/// Startup handles committed to the client only after app admits the corresponding transport task.
pub(crate) struct TtyStartCommit {
    source: ResourceEpoch,
    output: TtyOutputSender,
    progress: Rc<TransportProgress>,
    cancel: watch::Sender<bool>,
    pending_requests: bool,
}

impl TtyStartCommit {
    /// Resource epoch that must be admitted before committing startup handles.
    pub(crate) fn source(&self) -> ResourceEpoch {
        self.source
    }
}

/// A requested startup could not prepare its native resources; this drive must stop without commit.
pub(crate) struct TtyStartUnavailable;

/// One synchronous stop boundary: app either admits restoration or receives the completed outcome.
#[must_use]
pub(crate) enum TtyStopStep {
    Restore {
        source: ResourceEpoch,
        intent: QuiesceIntent,
        // Boxed: the restore snapshot dwarfs the common no-op completion returned on every drive.
        task: Box<TtyRestore>,
    },
    Complete(TtyDriveOutcome),
}

/// Server-side terminal/resource coordination, with no client borrow retained across native operations.
pub(crate) struct TtyLifecycle<'core, 'driver> {
    server: ServerBorrow<'core>,
    key: ClientKey,
    resources: &'driver mut IoResources,
    events: &'driver TtyEventSender,
    data: &'driver DataEntrySender,
}

impl<'core, 'driver> TtyLifecycle<'core, 'driver> {
    /// Borrows disjoint role facilities at the original terminal drive point.
    pub(crate) fn new(
        server: ServerBorrow<'core>,
        key: ClientKey,
        resources: &'driver mut IoResources,
        events: &'driver TtyEventSender,
        data: &'driver DataEntrySender,
    ) -> Self {
        Self {
            server,
            key,
            resources,
            events,
            data,
        }
    }

    /// Lends the same resource table to app task admission between prepare and commit.
    pub(crate) fn resources_mut(&mut self) -> &mut IoResources {
        self.resources
    }

    /// Prepares startup without committing active state; `None` means no startup was requested.
    /// An unsuccessful requested start ends this drive before output/stop processing, as before.
    /// Pending queries are taken before any fallible operation so command completion is not replayed.
    pub(crate) fn prepare_start(
        &mut self,
    ) -> Result<Option<(TtyTransport, TtyStartCommit)>, TtyStartUnavailable> {
        let server = self.server;
        let client = ClientView::new(server.clients(), self.key);
        let Some((resource, lifecycle)) = client.read(|client| TtyDriver::requested_start(client.tty())) else {
            return Ok(None);
        };
        let pending_requests = client.update(|client| TtyDriver::take_start_requests(client.tty_mut()));
        let resource = resource.ok_or(TtyStartUnavailable)?;
        let has_fd = client.read(|client| {
            client
                .fd()
                .is_some()
        });
        let configured = if has_fd {
            self.resources
                .descriptor(resource)
                .ok()
                .map(|fd| set_nonblocking(fd, true))
        } else {
            None
        };
        if !matches!(configured, Some(Ok(()))) {
            client.update(|client| TtyDriver::request_close(client.tty_mut()));
            return Err(TtyStartUnavailable);
        }
        let source = if lifecycle == TtyNativeLifecycle::Suspended {
            self.resources
                .resume(resource)
        } else {
            self.resources
                .source(resource)
        }
        .map_err(|_| TtyStartUnavailable)?;
        let lease = self
            .resources
            .try_lease_pollable(resource)
            .map_err(|_| TtyStartUnavailable)?;
        let progress = self
            .resources
            .transport_progress(resource)
            .map_err(|_| TtyStartUnavailable)?;
        let events = self
            .events
            .clone();
        let data = self
            .data
            .clone();
        let (output, receiver) = tty_output_channel();
        let (cancel, cancellation) = watch::channel(false);
        let transport = TtyTransport::new(
            source,
            lease,
            receiver,
            events,
            cancellation,
            Rc::clone(&progress),
            ResourceFlowProducer::new(source, data),
        );
        Ok(Some((
            transport,
            TtyStartCommit {
                source,
                output,
                progress,
                cancel,
                pending_requests,
            },
        )))
    }

    /// Commits Active before startup output, pending queries and the theme-colour callback.
    pub(crate) fn commit_start(&self, start: TtyStartCommit) {
        ClientView::new(
            self.server
                .clients(),
            self.key,
        )
        .update(|client| {
            TtyDriver::commit_start(
                client.tty_mut(),
                self.server
                    .mux()
                    .deadlines(),
                start.source,
                start.output,
                start.progress,
                start.cancel,
                start.pending_requests,
            );
        });
        client_terminal::start(self.server, self.key, self.resources);
        client_appearance::update_theme_colours(
            self.server
                .formats(),
            self.key,
        );
    }

    /// Submits output, cancels/quiesces and waits for active-task retirement before preparing restore.
    /// The completed resource barrier remains the only path to fd/term release and Closed delivery.
    pub(crate) fn stop(&mut self) -> TtyStopStep {
        let client = ClientView::new(
            self.server
                .clients(),
            self.key,
        );
        let Some((intent, resource, lifecycle)) =
            client.update(|client| TtyDriver::submit_requested_stop(client.tty_mut()))
        else {
            return TtyStopStep::Complete(TtyDriveOutcome::None);
        };
        if !self.begin_stop(resource, intent, lifecycle) {
            return TtyStopStep::Complete(TtyDriveOutcome::None);
        }
        let (lifecycle, source) = client.read(|client| TtyDriver::state(client.tty()));
        let TtyNativeLifecycle::Quiescing {
            intent,
            restore_started,
        } = lifecycle
        else {
            return TtyStopStep::Complete(TtyDriveOutcome::None);
        };
        let source = source.expect("quiescing TTY has no epoch");
        if self
            .resources
            .has_task(source)
        {
            return TtyStopStep::Complete(TtyDriveOutcome::None);
        }
        if restore_started {
            return TtyStopStep::Complete(self.finish_stop(resource));
        }
        let Some(plan) = client.update(|client| TtyDriver::take_restore_plan(client.tty_mut())) else {
            return TtyStopStep::Complete(TtyDriveOutcome::None);
        };
        let Ok(lease) = self
            .resources
            .try_lease_quiescing(resource)
        else {
            return TtyStopStep::Complete(TtyDriveOutcome::None);
        };
        let producer = ResourceFlowProducer::new(
            source,
            self.data
                .clone(),
        );
        let clients = self
            .server
            .clients();
        let task = TtyRestore::new(clients.tty(), source, lease, plan, producer);
        TtyStopStep::Restore {
            source,
            intent,
            task: Box::new(task),
        }
    }

    /// Marks restoration started only after app accepts its task metadata and owned future.
    pub(crate) fn commit_restore(&self, intent: QuiesceIntent) {
        ClientView::new(
            self.server
                .clients(),
            self.key,
        )
        .update(|client| TtyDriver::quiescing(client.tty_mut(), intent, true));
    }

    /// Cancels transport before resource quiescence; idle/suspended close skips restoration.
    fn begin_stop(
        &mut self,
        resource: ResourceId,
        intent: QuiesceIntent,
        lifecycle: TtyNativeLifecycle,
    ) -> bool {
        let client = ClientView::new(
            self.server
                .clients(),
            self.key,
        );
        if lifecycle == TtyNativeLifecycle::Active {
            client.update(|client| TtyDriver::cancel(client.tty_mut()));
            match self
                .resources
                .lifecycle(resource)
            {
                Ok(ResourceLifecycle::Active) => {
                    if self
                        .resources
                        .begin_quiesce(resource, intent)
                        .is_err()
                    {
                        return false;
                    }
                }
                Ok(ResourceLifecycle::Quiescing(current)) if current == intent => {}
                Ok(_) | Err(_) => return false,
            }
            client.update(|client| TtyDriver::quiescing(client.tty_mut(), intent, false));
        } else if lifecycle == TtyNativeLifecycle::Idle
            || lifecycle == TtyNativeLifecycle::Suspended && intent == QuiesceIntent::Close
        {
            if self
                .resources
                .begin_quiesce(resource, intent)
                .is_err()
            {
                return false;
            }
            client.update(|client| TtyDriver::quiescing(client.tty_mut(), intent, true));
        }
        true
    }

    /// Forgets fd after the barrier, then retires deadlines/term before keys, OPENED and buffers.
    fn finish_stop(&mut self, resource: ResourceId) -> TtyDriveOutcome {
        let Ok(outcome) = self
            .resources
            .finish_quiesce(resource)
        else {
            return TtyDriveOutcome::None;
        };
        let clients = self
            .server
            .clients();
        let mux = self
            .server
            .mux();
        let client = ClientView::new(clients, self.key);
        let (outcome, term) = client.update(|client| {
            TtyDriver::finish_stop(client.tty_mut(), &outcome);
            if matches!(outcome, QuiesceOutcome::Suspended) {
                return (TtyDriveOutcome::Suspended, None);
            }
            client.forget_fd();
            let tty = client.tty_mut();
            let notify_peer = TtyDriver::take_close_notification(tty);
            let term = tty.take_close_term(mux.deadlines());
            (
                TtyDriveOutcome::Closed {
                    notify_peer,
                },
                term,
            )
        });
        if let Some(term) = term {
            term.release(clients.tty());
        }
        if matches!(outcome, TtyDriveOutcome::Closed { .. }) {
            client.update(|client| {
                client
                    .tty_mut()
                    .finish_close()
            });
        }
        outcome
    }
}
