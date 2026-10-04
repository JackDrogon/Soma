use super::*;

pub(super) fn server_client_handle_redraw_due(due: DueDeadline) {
    if due.owner != DeadlineOwner::Role || due.kind != DeadlineKind::Redraw {
        return;
    }
    crate::log_debug!("redraw timer fired");
}

/// Redraw scheduling and output effects for one stable client identity.
pub(super) struct ClientRedraw<'a> {
    core: &'a CoreState,
    key: ClientKey,
}

impl<'a> ClientRedraw<'a> {
    pub(super) fn new(core: &'a CoreState, key: ClientKey) -> Self {
        Self {
            core,
            key,
        }
    }

    /// Defers blocked redraws, draws dirty panes before the screen, then restores terminal state.
    pub(super) fn check(&self) {
        let core = self.core;
        let Some((window_key, mode, flags, pending_bytes, blocked, redraw_needed)) =
            core.with_registry(|registry| {
                let client = registry
                    .client(self.key)
                    .expect("redraw client disappeared");
                let flags = client.flags();
                if flags.intersects(ClientFlags::CONTROL | ClientFlags::SUSPENDED) {
                    return None;
                }
                let window = registry
                    .client_current_window(self.key)
                    .expect("client window disappeared");
                if flags.intersects(ClientFlags::ALL_REDRAW) {
                    crate::log_debug!(
                        "{}: redraw{}{}{}{}{}",
                        LogBytes(client.name()),
                        if flags.contains(ClientFlags::REDRAW_WINDOW) {
                            " window"
                        } else {
                            ""
                        },
                        if flags.contains(ClientFlags::REDRAW_STATUS) {
                            " status"
                        } else {
                            ""
                        },
                        if flags.contains(ClientFlags::REDRAW_BORDERS) {
                            " borders"
                        } else {
                            ""
                        },
                        if flags.contains(ClientFlags::REDRAW_OVERLAY) {
                            " overlay"
                        } else {
                            ""
                        },
                        if flags.contains(ClientFlags::REDRAW_MENU) {
                            " menu"
                        } else {
                            ""
                        }
                    );
                }
                let redraw_needed = flags.intersects(ClientFlags::ALL_REDRAW | ClientFlags::REDRAW_SCROLLBARS)
                    || window
                        .pane_keys()
                        .any(|key| {
                            registry
                                .pane(key)
                                .expect("window pane disappeared")
                                .flags()
                                .intersects(PaneFlags::REDRAW | PaneFlags::REDRAWSCROLLBAR)
                        });
                Some((
                    window
                        .key()
                        .expect("client window missing key"),
                    client
                        .tty()
                        .mode(),
                    flags,
                    client
                        .tty()
                        .output_len(),
                    client
                        .tty()
                        .flags()
                        .contains(TtyFlags::BLOCK),
                    redraw_needed,
                ))
            })
        else {
            return;
        };
        if !redraw_needed {
            core.with_registry_mut(|registry| {
                registry
                    .client_mut(self.key)
                    .expect("redraw client disappeared")
                    .clear_status_force()
            });
            return;
        }
        if pending_bytes != 0 || blocked {
            core.with_registry(|registry| {
                let client = registry
                    .client(self.key)
                    .expect("redraw client disappeared");
                if pending_bytes != 0 {
                    crate::log_debug!("{}: redraw deferred ({pending_bytes} left)", LogBytes(client.name()));
                } else {
                    crate::log_debug!("{}: redraw deferred (blocked)", LogBytes(client.name()));
                }
            });
            if !core.is_armed(DeadlineOwner::Role, DeadlineKind::Redraw) {
                crate::log_debug!("redraw timer started");
                let order = core.role_deadline_order(DeadlineKind::Redraw);
                core.arm(
                    DeadlineOwner::Role,
                    DeadlineKind::Redraw,
                    order,
                    Instant::now() + Duration::from_millis(1),
                );
            }
            core.with_registry_mut(|registry| {
                let window = registry
                    .window(window_key)
                    .expect("client window disappeared");
                let mut flags = ClientFlags::empty();
                for key in window.pane_keys() {
                    let pane = registry
                        .pane(key)
                        .expect("window pane disappeared");
                    if pane
                        .flags()
                        .contains(PaneFlags::REDRAW)
                    {
                        flags.insert(ClientFlags::REDRAW_WINDOW);
                        break;
                    }
                    if pane
                        .flags()
                        .contains(PaneFlags::REDRAWSCROLLBAR)
                    {
                        flags.insert(ClientFlags::REDRAW_SCROLLBARS);
                    }
                }
                registry
                    .client_mut(self.key)
                    .expect("redraw client disappeared")
                    .request_redraw_of(flags);
            });
            return;
        }

        let saved_flags = core.with_registry_mut(|registry| {
            let client = registry
                .client_mut(self.key)
                .expect("redraw client disappeared");
            crate::log_debug!("{}: redraw needed", LogBytes(client.name()));
            let saved = client
                .tty()
                .flags()
                & (TtyFlags::BLOCK | TtyFlags::FREEZE | TtyFlags::NO_CURSOR);
            let tty = client.tty_mut();
            tty.remove_flags(TtyFlags::BLOCK | TtyFlags::FREEZE);
            tty.insert_flags(TtyFlags::NO_CURSOR);
            saved
        });
        if !flags.contains(ClientFlags::REDRAW_WINDOW) {
            let panes = core
                .with_registry(|registry| registry.window_pane_keys(window_key))
                .unwrap_or_default();
            for pane_key in panes {
                let state = core.with_registry(|registry| {
                    let pane = registry.pane(pane_key)?;
                    let client = registry.client(self.key)?;
                    Some((
                        pane.id(),
                        pane.flags(),
                        client
                            .flags()
                            .contains(ClientFlags::REDRAW_SCROLLBARS),
                    ))
                });
                let Some((id, flags, scrollbars)) = state else { continue };
                if flags.contains(PaneFlags::REDRAW) {
                    crate::log_debug!("server_client_check_redraw: redraw pane %{}", id.get());
                    ScreenRedraw::new(core).pane(self.key, pane_key);
                } else if flags.contains(PaneFlags::REDRAWSCROLLBAR) || scrollbars {
                    crate::log_debug!("server_client_check_redraw: redraw scrollbar %{}", id.get());
                    ScreenRedraw::new(core).pane_scrollbar(self.key, pane_key);
                }
            }
        }
        let session = core.with_registry(|registry| {
            let client = registry
                .client(self.key)
                .expect("redraw client disappeared");
            client
                .flags()
                .intersects(ClientFlags::ALL_REDRAW)
                .then(|| {
                    client
                        .session_key()
                        .expect("attached client has no session key")
                })
        });
        if let Some(session) = session {
            if option_number(core, OptionOwner::Session(session), b"set-titles") != 0 {
                ClientAppearance::new(core, self.key).set_title();
                Client::set_path(core, self.key);
            }
            Client::set_progress_bar(core, self.key);
            ScreenRedraw::new(core).screen(self.key);
        }
        core.with_registry_mut(|registry| {
            let tty = registry
                .client_mut(self.key)
                .expect("redraw client disappeared")
                .tty_mut();
            tty.remove_flags(TtyFlags::NO_CURSOR);
            tty.insert_flags(saved_flags & TtyFlags::NO_CURSOR);
        });
        dispatch_client_tty_output(core, self.key, TtyOutputCommand::Mode(mode, None));
        core.with_registry_mut(|registry| {
            let client = registry
                .client_mut(self.key)
                .expect("redraw client disappeared");
            let tty = client.tty_mut();
            tty.remove_flags(TtyFlags::BLOCK | TtyFlags::FREEZE | TtyFlags::NO_CURSOR);
            tty.insert_flags(saved_flags);
            let bytes = client.finish_redraw();
            crate::log_debug!("{}: redraw added {} bytes", LogBytes(client.name()), bytes);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod scheduling {
        use super::*;
        use crate::config::options::OptionStore;

        /// An attached client with an empty window, using the existing registered-session fixture.
        fn attached_client(core: &CoreState) -> ClientKey {
            let session_key = test_support::session(core, b"redraw");
            let orders = (core.new_deadline_order(), core.new_deadline_order(), core.new_deadline_order());
            let window = crate::mux::window::Window::create(
                crate::geometry::Size::default(),
                crate::geometry::Size::default(),
                orders,
                Box::new(OptionStore::new(Some(crate::config::options::OptionScope::WINDOW))),
                Default::default(),
            );
            core.with_registry_mut(|registry| {
                let window_key = registry
                    .window_registry_mut()
                    .create_window(Box::new(window));
                let link_key = registry
                    .winlinks_mut()
                    .add_winlink(session_key, 0)
                    .expect("test link");
                registry
                    .winlink_mut(link_key)
                    .unwrap()
                    .link_window(window_key);
                registry
                    .window_mut(window_key)
                    .unwrap()
                    .add_winlink_key(link_key);
                registry
                    .session_mut(session_key)
                    .unwrap()
                    .set_current_key(Some(link_key));
            });
            test_support::register_test_client_with_session(core, b"redraw", session_key)
        }

        /// Given no dirty pane or redraw request, when checked, then only STATUS_FORCE is cleared.
        #[test]
        fn idle_redraw_clears_status_force_without_scheduling() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let key = attached_client(&core);
            core.with_registry_mut(|registry| {
                let client = registry
                    .client_mut(key)
                    .unwrap();
                client.request_redraw_of(ClientFlags::STATUS_FORCE);
            });

            // When
            ClientRedraw::new(&core, key).check();

            // Then
            assert_eq!(
                core.with_registry(|registry| registry
                    .client(key)
                    .unwrap()
                    .flags()),
                ClientFlags::empty()
            );
            assert!(!core.is_armed(DeadlineOwner::Role, DeadlineKind::Redraw));
        }

        /// Given blocked output and requested redraw, when checked, then flags stay pending behind one timer.
        #[test]
        fn blocked_redraw_preserves_flags_and_arms_one_deadline() {
            // Given
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let core = crate::app::core::test_support::test_core();
            let key = attached_client(&core);
            let flags = ClientFlags::REDRAW_SCROLLBARS | ClientFlags::STATUS_FORCE;
            core.with_registry_mut(|registry| {
                let client = registry
                    .client_mut(key)
                    .unwrap();
                client.request_redraw_of(flags);
                client
                    .tty_mut()
                    .insert_flags(TtyFlags::BLOCK);
            });

            // When
            ClientRedraw::new(&core, key).check();
            ClientRedraw::new(&core, key).check();

            // Then
            assert_eq!(
                core.with_registry(|registry| registry
                    .client(key)
                    .unwrap()
                    .flags()),
                flags
            );
            assert!(core.is_armed(DeadlineOwner::Role, DeadlineKind::Redraw));
        }
    }
}
