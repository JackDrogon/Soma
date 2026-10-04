use super::*;
use crate::app::core::CoreState;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum TtyNativeLifecycle {
    #[default]
    Unregistered,
    Idle,
    Active,
    Quiescing {
        intent: QuiesceIntent,
        restore_started: bool,
    },
    Suspended,
    Closed,
}

#[derive(Default)]
pub(crate) struct TtyNative {
    resource: Option<ResourceId>,
    source: Option<ResourceEpoch>,
    lifecycle: TtyNativeLifecycle,
    output: Option<TtyOutputSender>,
    cancel: Option<watch::Sender<bool>>,
    progress: Option<Rc<TransportProgress>>,
    requested_start: bool,
    requested_stop: Option<QuiesceIntent>,
    key_expired: bool,
    restore_plan: Option<RestorePlan>,
    notify_closed: bool,
    pending_lock: Option<Vec<u8>>,
}

impl TtyNative {
    pub(super) fn output(&self) -> Option<&TtyOutputSender> {
        self.output
            .as_ref()
    }

    pub(super) fn connect_output(&mut self, output: TtyOutputSender, progress: Rc<TransportProgress>) {
        self.output = Some(output);
        self.progress = Some(progress);
    }

    pub(super) fn request_start(&mut self) {
        self.requested_start = true;
    }

    pub(super) fn has_restore_plan(&self) -> bool {
        self.restore_plan
            .is_some()
    }

    pub(super) fn prepare_restore(&mut self, plan: Option<RestorePlan>) {
        self.restore_plan = plan;
    }

    pub(super) fn request_close(&mut self, notify_peer: bool) {
        self.requested_stop = Some(QuiesceIntent::Close);
        self.notify_closed |= notify_peer;
    }

    pub(crate) fn register(&mut self, source: ResourceEpoch, progress: Rc<TransportProgress>) {
        self.resource = Some(source.resource());
        self.source = Some(source);
        self.progress = Some(progress);
        self.lifecycle = TtyNativeLifecycle::Idle;
    }

    pub(crate) fn source(&self) -> Option<ResourceEpoch> {
        self.source
    }

    pub(crate) fn resource(&self) -> Option<ResourceId> {
        self.resource
    }

    pub(crate) fn stop_intent(&self) -> Option<QuiesceIntent> {
        self.requested_stop
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.lifecycle == TtyNativeLifecycle::Closed
    }

    pub(crate) fn deadline_owner(&self) -> Option<DeadlineOwner> {
        Some(DeadlineOwner::Tty {
            resource: self.resource?,
            epoch: self
                .source?
                .epoch(),
        })
    }

    pub(crate) fn set_key_expired(&mut self, expired: bool) {
        self.key_expired = expired;
    }

    pub(crate) fn key_expired(&self) -> bool {
        self.key_expired
    }

    pub(crate) fn defer_lock(&mut self, command: Vec<u8>) {
        self.pending_lock = Some(command);
    }

    pub(crate) fn take_lock_command(&mut self) -> Option<Vec<u8>> {
        self.pending_lock
            .take()
    }

    pub(super) fn request_suspend(&mut self, plan: Option<RestorePlan>) {
        self.prepare_restore(plan);
        self.requested_stop = Some(QuiesceIntent::Suspend);
    }

    pub(super) fn progress(&self) -> Option<&TransportProgress> {
        self.progress
            .as_deref()
    }

    pub(super) fn discard_submitted(&self) -> usize {
        self.progress()
            .map_or(0, |progress| {
                progress
                    .discard_submitted()
                    .bytes
            })
    }

    #[cfg(soma_internal_resource_probe)]
    fn census(&self, census: &mut crate::runtime::census::ResourceCensus) {
        if let Some(progress) = &self.progress {
            census.add_unbacked_payload(progress.outstanding());
        }
        if let Some(pending) = &self.pending_lock {
            census.add_payload(pending.len(), pending.capacity());
        }
    }
}

#[cfg(soma_internal_resource_probe)]
impl crate::app::driver::IoContext<'_> {
    /// Report what every client's TTY holds itself.
    pub(crate) fn census_ttys(&mut self, census: &mut crate::runtime::census::ResourceCensus) {
        self.core()
            .with_registry(|registry| {
                for client in registry.clients() {
                    let tty = client.tty();
                    census.add_payload(
                        tty.input
                            .len(),
                        tty.input
                            .capacity(),
                    );
                    tty.native
                        .census(census);
                    tty.output
                        .census(census);
                }
            });
        census.cover(crate::runtime::census::OwnerFamily::Tty);
    }
}

#[derive(Clone, Copy)]
pub(crate) struct TtyClientHandle<'a> {
    core: &'a CoreState,
    key: ClientKey,
}

impl<'a> TtyClientHandle<'a> {
    pub(crate) fn new(core: &'a CoreState, key: ClientKey) -> Self {
        Self {
            core,
            key,
        }
    }

    pub(crate) fn with_core<R>(self, use_core: impl FnOnce(&crate::app::core::CoreState) -> R) -> R {
        use_core(self.core)
    }

    pub(crate) fn read<R>(self, use_client: impl FnOnce(&Client) -> R) -> R {
        self.with_core(|core| {
            core.with_registry(|registry| {
                use_client(
                    registry
                        .client(self.key)
                        .expect("TTY client is not registered"),
                )
            })
        })
    }

    pub(crate) fn update<R>(self, use_client: impl FnOnce(&mut Client) -> R) -> R {
        self.with_core(|core| {
            core.with_registry_mut(|registry| {
                use_client(
                    registry
                        .client_mut(self.key)
                        .expect("TTY client is not registered"),
                )
            })
        })
    }

    pub(crate) fn add_features(self, features: &[u8]) {
        self.update(|client| client.add_terminal_features(features, b","));
    }

    pub(crate) fn default_features(self, name: &[u8], version: u32) {
        self.update(|client| client.apply_default_features(name, version));
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TtyDriveOutcome {
    None,
    Suspended,
    Closed {
        notify_peer: bool,
    },
}

/// Drives one registered terminal without retaining a client borrow across transport operations.
pub(crate) struct TtyDriver<'core, 'driver> {
    core: &'core CoreState,
    key: ClientKey,
    driver: &'driver mut crate::app::driver::RoleDriver,
}

impl<'core, 'driver> TtyDriver<'core, 'driver> {
    pub(crate) fn new(
        core: &'core CoreState,
        key: ClientKey,
        driver: &'driver mut crate::app::driver::RoleDriver,
    ) -> Self {
        Self {
            core,
            key,
            driver,
        }
    }

    fn read<R>(&self, read: impl FnOnce(&Tty) -> R) -> R {
        self.core
            .with_registry(|registry| {
                let client = registry
                    .client(self.key)
                    .expect("TTY client is not registered");
                read(client.tty())
            })
    }

    fn update<R>(&self, update: impl FnOnce(&mut Tty) -> R) -> R {
        self.core
            .with_registry_mut(|registry| {
                let client = registry
                    .client_mut(self.key)
                    .expect("TTY client is not registered");
                update(client.tty_mut())
            })
    }

    pub(crate) fn drive(&mut self) -> TtyDriveOutcome {
        // Commit startup before terminal output or theme callbacks can inspect the client.
        let start = self.read(|tty| {
            let native = &*tty.native;
            (native.requested_start
                && matches!(native.lifecycle, TtyNativeLifecycle::Idle | TtyNativeLifecycle::Suspended))
            .then_some((native.resource, native.lifecycle))
        });
        if let Some((resource, lifecycle)) = start {
            let Some(resource) = resource else {
                return TtyDriveOutcome::None;
            };
            let configured = TtyClient::new(self.core, self.key).with_fd(
                self.driver
                    .io_context()
                    .resources(),
                |fd| set_nonblocking(fd, true),
            );
            let Some(Ok(())) = configured else {
                self.update(|tty| {
                    tty.native
                        .requested_stop = Some(QuiesceIntent::Close)
                });
                return TtyDriveOutcome::None;
            };
            if lifecycle == TtyNativeLifecycle::Suspended {
                self.update(|tty| tty.retire_deadlines(self.core));
            }
            let (source, lease, progress, events, data) = {
                let mut io = self
                    .driver
                    .io_context();
                let source = if lifecycle == TtyNativeLifecycle::Suspended {
                    io.resources_mut()
                        .resume(resource)
                } else {
                    io.resources()
                        .source(resource)
                };
                let Ok(source) = source else {
                    return TtyDriveOutcome::None;
                };
                let Ok(lease) = io
                    .resources()
                    .try_lease_pollable(resource)
                else {
                    return TtyDriveOutcome::None;
                };
                let Ok(progress) = io
                    .resources()
                    .transport_progress(resource)
                else {
                    return TtyDriveOutcome::None;
                };
                (source, lease, progress, io.tty_events(), io.data_entry())
            };
            let (output, output_receiver) = tty_output_channel();
            let (cancel, cancel_receiver) = watch::channel(false);
            let transport = TtyTransport::new(
                source,
                lease,
                output_receiver,
                events,
                cancel_receiver,
                Rc::clone(&progress),
                ResourceFlowProducer::new(source, data),
            );
            if self
                .driver
                .try_spawn_io_task(TaskMetadata::new(source, IoTaskKind::TtyActive), transport.run())
                .is_err()
            {
                return TtyDriveOutcome::None;
            }
            self.update(|tty| {
                let native = &mut *tty.native;
                native.source = Some(source);
                native.connect_output(output, progress);
                native.cancel = Some(cancel);
                native.lifecycle = TtyNativeLifecycle::Active;
                native.requested_start = false;
            });
            TtyClient::new(self.core, self.key).start(
                self.driver
                    .io_context()
                    .resources(),
            );
            ClientView::new(self.core, self.key).update_from_tty(TtyClientUpdate::ThemeColours);
        }

        // Drain queued output, stop its task, then restore only after that task has retired.
        let stop = self.update(|tty| {
            tty.submit_output();
            let native = &*tty.native;
            Some((native.requested_stop?, native.resource?, native.lifecycle))
        });
        let Some((intent, resource, lifecycle)) = stop else {
            return TtyDriveOutcome::None;
        };
        if lifecycle == TtyNativeLifecycle::Active {
            self.update(|tty| {
                let native = &mut *tty.native;
                if let Some(cancel) = native
                    .cancel
                    .take()
                {
                    cancel.send_replace(true);
                }
                native
                    .output
                    .take();
            });
            let mut io = self
                .driver
                .io_context();
            match io
                .resources()
                .lifecycle(resource)
            {
                Ok(crate::runtime::io::ResourceLifecycle::Active) => {
                    if io
                        .resources_mut()
                        .begin_quiesce(resource, intent)
                        .is_err()
                    {
                        return TtyDriveOutcome::None;
                    }
                }
                Ok(crate::runtime::io::ResourceLifecycle::Quiescing(current)) if current == intent => {}
                Ok(_) | Err(_) => return TtyDriveOutcome::None,
            }
            self.update(|tty| {
                tty.native
                    .lifecycle = TtyNativeLifecycle::Quiescing {
                    intent,
                    restore_started: false,
                }
            });
        } else if lifecycle == TtyNativeLifecycle::Idle
            || lifecycle == TtyNativeLifecycle::Suspended && intent == QuiesceIntent::Close
        {
            if self
                .driver
                .io_context()
                .resources_mut()
                .begin_quiesce(resource, intent)
                .is_err()
            {
                return TtyDriveOutcome::None;
            }
            self.update(|tty| {
                tty.native
                    .lifecycle = TtyNativeLifecycle::Quiescing {
                    intent,
                    restore_started: true,
                }
            });
        }
        let (lifecycle, source) = self.read(|tty| {
            let native = &tty.native;
            (native.lifecycle, native.source)
        });
        let TtyNativeLifecycle::Quiescing {
            intent,
            restore_started,
        } = lifecycle
        else {
            return TtyDriveOutcome::None;
        };
        let source = source.expect("quiescing TTY has no epoch");
        if self
            .driver
            .io_context()
            .resources()
            .has_task(source)
        {
            return TtyDriveOutcome::None;
        }
        if !restore_started {
            let Some(plan) = self.update(|tty| {
                tty.native
                    .restore_plan
                    .take()
            }) else {
                return TtyDriveOutcome::None;
            };
            let (lease, data) = {
                let io = self
                    .driver
                    .io_context();
                let Ok(lease) = io
                    .resources()
                    .try_lease_tty_restore(resource)
                else {
                    return TtyDriveOutcome::None;
                };
                (lease, io.data_entry())
            };
            let restore =
                TtyRestore::new(self.core, source, lease, plan, ResourceFlowProducer::new(source, data));
            if self
                .driver
                .try_spawn_io_task(TaskMetadata::new(source, IoTaskKind::TtyRestore), restore.run())
                .is_err()
            {
                return TtyDriveOutcome::None;
            }
            self.update(|tty| {
                tty.native
                    .lifecycle = TtyNativeLifecycle::Quiescing {
                    intent,
                    restore_started: true,
                }
            });
            return TtyDriveOutcome::None;
        }

        // The close barrier owns resource retirement; only now may client terminal state be cleared.
        let Ok(outcome) = self
            .driver
            .io_context()
            .resources_mut()
            .finish_quiesce(resource)
        else {
            return TtyDriveOutcome::None;
        };
        self.core
            .with_registry_mut(|registry| {
                let client = registry
                    .client_mut(self.key)
                    .expect("TTY client is not registered");
                let tty = client.tty_mut();
                let native = &mut tty.native;
                native.requested_stop = None;
                match outcome {
                    crate::runtime::io::QuiesceOutcome::Suspended => {
                        native.lifecycle = TtyNativeLifecycle::Suspended;
                        TtyDriveOutcome::Suspended
                    }
                    crate::runtime::io::QuiesceOutcome::Closed => {
                        native.lifecycle = TtyNativeLifecycle::Closed;
                        client.forget_fd();
                        let tty = client.tty_mut();
                        let native = &mut tty.native;
                        let notify_peer = native.notify_closed;
                        native.notify_closed = false;
                        tty.finish_close(self.core);
                        TtyDriveOutcome::Closed {
                            notify_peer,
                        }
                    }
                }
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod registration {
        use super::*;
        use crate::runtime::identity::IoEpoch;

        /// Given an unopened transport, when registered, then its resource and deadline share one epoch.
        #[test]
        fn registration_sets_the_resource_and_deadline_owner() {
            // Given
            let resource = ResourceId::new(1, 1).unwrap();
            let source = ResourceEpoch::new(resource, IoEpoch::INITIAL);
            let mut native = TtyNative::default();
            assert_eq!(native.lifecycle, TtyNativeLifecycle::Unregistered, "unopened transport is registered");
            assert_eq!(native.source(), None, "unopened transport has a source");
            assert_eq!(native.resource(), None, "unopened transport has a resource");
            assert_eq!(native.deadline_owner(), None, "unopened transport has a deadline owner");

            // When
            native.register(source, Rc::new(TransportProgress::default()));

            // Then
            assert_eq!(native.source(), Some(source), "registration changed the source");
            assert_eq!(native.resource(), Some(resource), "registration changed the resource");
            assert_eq!(native.lifecycle, TtyNativeLifecycle::Idle, "registration did not become idle");
            assert_eq!(
                native.deadline_owner(),
                Some(DeadlineOwner::Tty {
                    resource,
                    epoch: IoEpoch::INITIAL,
                }),
                "deadline owner differs from transport"
            );
        }
    }

    mod client_features {
        use super::*;
        use crate::app::server_client::test_support::register_test_client;
        use crate::terminal::tty_features::tty_get_features;

        /// Given an explicit exclusion, when later feature replies add it, then it remains disabled.
        #[test]
        fn exclusions_survive_later_feature_replies() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let key = register_test_client(&core, b"features\xff");
            let client = TtyClientHandle::new(&core, key);
            client.add_features(b"256,clipboard@");

            // When
            client.add_features(b"clipboard,focus");

            // Then
            let names = client.read(|client| tty_get_features(client.effective_features()));
            assert_eq!(names.as_bytes(), b"256,focus", "excluded clipboard was restored");
        }

        /// Given a feature reply with an unknown name, when parsed, then only preceding names are applied.
        #[test]
        fn unknown_feature_ends_the_reply() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let key = register_test_client(&core, b"features");
            let client = TtyClientHandle::new(&core, key);

            // When
            client.add_features(b"256,unknown,focus");

            // Then
            let names = client.read(|client| tty_get_features(client.effective_features()));
            assert_eq!(names.as_bytes(), b"256", "features after the unknown name were applied");
        }
    }

    mod close_request {
        use super::*;

        /// Given a terminal already closed, when close is repeated, then no new stop is submitted.
        #[test]
        fn repeated_close_of_a_closed_terminal_is_idle() {
            // Given
            let mut terminal = Tty::new();
            terminal
                .native_mut()
                .lifecycle = TtyNativeLifecycle::Closed;
            // When
            let core = crate::app::core::test_support::test_core();
            terminal.request_close(&core, false, ClientFlags::empty(), true);
            // Then
            assert_eq!(
                terminal
                    .native()
                    .stop_intent(),
                None,
                "closed terminal restarted teardown"
            );
        }

        /// Given a requested peer notification, when close is requested again, then notification is not lost.
        #[test]
        fn repeated_close_keeps_the_peer_notification() {
            // Given
            let mut native = TtyNative::default();
            native.request_close(true);
            // When
            native.request_close(false);
            // Then
            assert_eq!(native.requested_stop, Some(QuiesceIntent::Close), "close intent changed");
            assert!(native.notify_closed, "repeated close lost notification");
            assert_eq!(native.lifecycle, TtyNativeLifecycle::Unregistered, "request advanced lifecycle");
        }
    }

    mod native_storage {
        use super::*;

        /// Given pending input and transport state, when the tty moves, then its owner retains both.
        #[test]
        fn moving_a_tty_preserves_input_and_transport_state() {
            // Given
            let mut tty = Tty::new();
            tty.feed_input(b"\xff\0\x1b[");
            tty.native_mut()
                .lifecycle = TtyNativeLifecycle::Suspended;
            tty.native_mut()
                .pending_lock = Some(b"lock\xff".to_vec());
            // When
            let mut moved = tty;
            moved.feed_input(b"A");
            // Then
            assert_eq!(moved.input(), b"\xff\0\x1b[A", "moving lost pending input");
            assert_eq!(
                moved
                    .native()
                    .lifecycle,
                TtyNativeLifecycle::Suspended,
                "transport lifecycle changed"
            );
            assert_eq!(
                moved
                    .native()
                    .pending_lock
                    .as_deref(),
                Some(b"lock\xff".as_slice()),
                "pending lock changed"
            );
            assert!(
                moved
                    .saved_termios()
                    .is_none(),
                "moving changed unopened termios state"
            );
        }
    }
}
