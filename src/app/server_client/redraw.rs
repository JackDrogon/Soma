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
                let flags = client.flags;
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
                                .flags
                                .intersects(PaneFlags::REDRAW | PaneFlags::REDRAWSCROLLBAR)
                        });
                Some((
                    window
                        .key
                        .expect("client window missing key"),
                    client
                        .tty
                        .mode,
                    flags,
                    client
                        .tty
                        .output_len(),
                    client
                        .tty
                        .flags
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
                    .flags
                    .remove(ClientFlags::STATUS_FORCE)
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
                let order = core
                    .role_deadline_order(DeadlineKind::Redraw)
                    .unwrap_or_else(|_| crate::fatal!(nix::errno::Errno::last(), "out of memory"));
                core.try_arm(
                    DeadlineOwner::Role,
                    DeadlineKind::Redraw,
                    order,
                    Instant::now() + Duration::from_millis(1),
                )
                .unwrap_or_else(|_| crate::fatal!(nix::errno::Errno::last(), "out of memory"));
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
                        .flags
                        .contains(PaneFlags::REDRAW)
                    {
                        flags.insert(ClientFlags::REDRAW_WINDOW);
                        break;
                    }
                    if pane
                        .flags
                        .contains(PaneFlags::REDRAWSCROLLBAR)
                    {
                        flags.insert(ClientFlags::REDRAW_SCROLLBARS);
                    }
                }
                registry
                    .client_mut(self.key)
                    .expect("redraw client disappeared")
                    .flags
                    .insert(flags);
            });
            return;
        }

        let saved_flags = core.with_registry_mut(|registry| {
            let client = registry
                .client_mut(self.key)
                .expect("redraw client disappeared");
            crate::log_debug!("{}: redraw needed", LogBytes(client.name()));
            let saved = client
                .tty
                .flags
                & (TtyFlags::BLOCK | TtyFlags::FREEZE | TtyFlags::NO_CURSOR);
            client
                .tty
                .flags = client
                .tty
                .flags
                & !(TtyFlags::BLOCK | TtyFlags::FREEZE)
                | TtyFlags::NO_CURSOR;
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
                        pane.id,
                        pane.flags,
                        client
                            .flags
                            .contains(ClientFlags::REDRAW_SCROLLBARS),
                    ))
                });
                let Some((id, flags, scrollbars)) = state else { continue };
                if flags.contains(PaneFlags::REDRAW) {
                    crate::log_debug!("server_client_check_redraw: redraw pane %{}", id.get());
                    redraw_pane(core, self.key, pane_key);
                } else if flags.contains(PaneFlags::REDRAWSCROLLBAR) || scrollbars {
                    crate::log_debug!("server_client_check_redraw: redraw scrollbar %{}", id.get());
                    redraw_pane_scrollbar(core, self.key, pane_key);
                }
            }
        }
        let session = core.with_registry(|registry| {
            let client = registry
                .client(self.key)
                .expect("redraw client disappeared");
            client
                .flags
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
            redraw_screen(core, self.key);
        }
        core.with_registry_mut(|registry| {
            let tty = &mut registry
                .client_mut(self.key)
                .expect("redraw client disappeared")
                .tty;
            tty.flags = tty.flags & !TtyFlags::NO_CURSOR | saved_flags & TtyFlags::NO_CURSOR;
        });
        dispatch_client_tty_output(core, self.key, TtyOutputCommand::Mode(mode, None));
        core.with_registry_mut(|registry| {
            let client = registry
                .client_mut(self.key)
                .expect("redraw client disappeared");
            client
                .tty
                .flags = client
                .tty
                .flags
                & !(TtyFlags::BLOCK | TtyFlags::FREEZE | TtyFlags::NO_CURSOR)
                | saved_flags;
            client
                .flags
                .remove(ClientFlags::ALL_REDRAW | ClientFlags::REDRAW_SCROLLBARS | ClientFlags::STATUS_FORCE);
            client.redraw = client
                .tty
                .output_len();
            crate::log_debug!("{}: redraw added {} bytes", LogBytes(client.name()), client.redraw);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod scheduling {
        use super::*;
        use crate::mux::window::WinLink;

        /// An attached client with an empty window, using the existing registered-session fixture.
        fn attached_client(core: &CoreState) -> ClientKey {
            let session_key = test_support::session(core, b"redraw");
            let key = crate::control::test_support::queued_client(core);
            core.with_registry_mut(|registry| {
                let mut window = Box::new(crate::mux::window::window_empty());
                window.model = Some(core.handle());
                let window_key = registry
                    .try_insert_window(window)
                    .unwrap_or_else(|_| panic!("test window registry full"));
                registry
                    .window_mut(window_key)
                    .unwrap()
                    .key = Some(window_key);
                let link = Box::new(WinLink {
                    idx: 0,
                    model: core.handle(),
                    key: None,
                    session: session_key,
                    window_key: Some(window_key),
                    flags: 0,
                });
                let link_key = registry
                    .try_insert_winlink(link)
                    .unwrap_or_else(|_| panic!("test link registry full"));
                registry
                    .winlink_mut(link_key)
                    .unwrap()
                    .key = Some(link_key);
                registry
                    .session_mut(session_key)
                    .unwrap()
                    .curw = Some(link_key);
                registry
                    .window_mut(window_key)
                    .unwrap()
                    .winlinks
                    .push(link_key);
                registry
                    .client_mut(key)
                    .unwrap()
                    .session = Some(session_key);
            });
            key
        }

        /// Given no dirty pane or redraw request, when checked, then only STATUS_FORCE is cleared.
        #[test]
        fn idle_redraw_clears_status_force_without_scheduling() {
            // Given
            let core = crate::app::core::test_core();
            let key = attached_client(&core);
            core.with_registry_mut(|registry| {
                let client = registry
                    .client_mut(key)
                    .unwrap();
                client
                    .flags
                    .insert(ClientFlags::STATUS_FORCE);
            });

            // When
            ClientRedraw::new(&core, key).check();

            // Then
            assert_eq!(
                core.with_registry(|registry| registry
                    .client(key)
                    .unwrap()
                    .flags),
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
            let core = crate::app::core::test_core();
            let key = attached_client(&core);
            let flags = ClientFlags::REDRAW_SCROLLBARS | ClientFlags::STATUS_FORCE;
            core.with_registry_mut(|registry| {
                let client = registry
                    .client_mut(key)
                    .unwrap();
                client.flags = flags;
                client
                    .tty
                    .flags
                    .insert(TtyFlags::BLOCK);
            });

            // When
            ClientRedraw::new(&core, key).check();
            ClientRedraw::new(&core, key).check();

            // Then
            assert_eq!(
                core.with_registry(|registry| registry
                    .client(key)
                    .unwrap()
                    .flags),
                flags
            );
            assert!(core.is_armed(DeadlineOwner::Role, DeadlineKind::Redraw));
        }
    }
}
