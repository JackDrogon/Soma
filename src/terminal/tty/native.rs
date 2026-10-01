use super::*;
use crate::app::core::CoreState;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TtyNativeLifecycle {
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

pub(crate) struct TtyNative {
    pub(crate) resource: Option<ResourceId>,
    pub(crate) source: Option<ResourceEpoch>,
    pub(crate) lifecycle: TtyNativeLifecycle,
    output: Option<TtyOutputSender>,
    cancel: Option<watch::Sender<bool>>,
    pub(crate) progress: Option<Rc<TransportProgress>>,
    requested_start: bool,
    pub(crate) requested_stop: Option<QuiesceIntent>,
    pub(crate) key_expired: bool,
    restore_plan: Option<RestorePlan>,
    notify_closed: bool,
    pub(crate) pending_lock: Option<Vec<u8>>,
}

impl TtyNative {
    pub(super) fn new() -> Self {
        Self {
            resource: None,
            source: None,
            lifecycle: TtyNativeLifecycle::Unregistered,
            output: None,
            cancel: None,
            progress: None,
            requested_start: false,
            requested_stop: None,
            key_expired: false,
            restore_plan: None,
            notify_closed: false,
            pending_lock: None,
        }
    }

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
                    let tty = &client.tty;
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
        self.update(|client| {
            crate::terminal::tty_features::tty_parse_features(
                features,
                b",",
                &mut client.term_features,
                Some(&mut client.term_nofeatures),
            );
        });
    }

    pub(crate) fn default_features(self, name: &[u8], version: u32) {
        self.update(|client| {
            crate::terminal::tty_features::default_features(
                name,
                version,
                &mut client.term_features,
                &mut client.term_nofeatures,
            );
        });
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
                read(
                    &registry
                        .client(self.key)
                        .expect("TTY client is not registered")
                        .tty,
                )
            })
    }

    fn update<R>(&self, update: impl FnOnce(&mut Tty) -> R) -> R {
        self.core
            .with_registry_mut(|registry| {
                update(
                    &mut registry
                        .client_mut(self.key)
                        .expect("TTY client is not registered")
                        .tty,
                )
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
            let Some(Ok(())) = TtyClient::new(self.core, self.key).with_fd(|fd| set_nonblocking(fd, true))
            else {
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
            TtyClient::new(self.core, self.key).start();
            server_client_update_from_tty(self.core, self.key, TtyClientUpdate::ThemeColours);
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
            (
                tty.native
                    .lifecycle,
                tty.native
                    .source,
            )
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
            let restore = TtyRestore::new(source, lease, plan, ResourceFlowProducer::new(source, data));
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
                client
                    .tty
                    .native
                    .requested_stop = None;
                match outcome {
                    crate::runtime::io::QuiesceOutcome::Suspended => {
                        client
                            .tty
                            .native
                            .lifecycle = TtyNativeLifecycle::Suspended;
                        TtyDriveOutcome::Suspended
                    }
                    crate::runtime::io::QuiesceOutcome::Closed => {
                        client
                            .tty
                            .native
                            .lifecycle = TtyNativeLifecycle::Closed;
                        client.fd = -1;
                        let notify_peer = client
                            .tty
                            .native
                            .notify_closed;
                        client
                            .tty
                            .native
                            .notify_closed = false;
                        client
                            .tty
                            .finish_close(self.core);
                        TtyDriveOutcome::Closed {
                            notify_peer,
                        }
                    }
                    crate::runtime::io::QuiesceOutcome::HandedOff(_) => TtyDriveOutcome::None,
                }
            })
    }
}
