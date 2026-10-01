use super::*;
use std::os::unix::ffi::OsStringExt;

/// Pane orchestration over the role root; registry borrows end before callbacks and I/O.
#[derive(Clone, Copy)]
pub(crate) struct Panes<'a> {
    core: &'a CoreState,
}

impl<'a> Panes<'a> {
    pub(crate) fn new(core: &'a CoreState) -> Self {
        Self {
            core,
        }
    }

    pub(crate) fn add(
        &self,
        window: WindowKey,
        other: Option<PaneKey>,
        history_limit: u32,
        flags: i32,
    ) -> PaneKey {
        let core = self.core;
        let other = core.with_registry(|registry| {
            let window = registry
                .window(window)
                .expect("pane parent disappeared");
            other.or(window.active_key())
        });
        let pane = self.create_pane(window, history_limit);
        core.with_registry_mut(|registry| {
            PaneRecordsMut::new(registry).insert_pane_order(window, pane, other, flags);
            let window = registry
                .window_mut(window)
                .expect("pane parent disappeared");
            redraw_invalidate_scene(window);
        });
        pane
    }

    pub(super) fn create_pane(&self, window: WindowKey, history_limit: u32) -> PaneKey {
        let core = self.core;
        let (width, height) = core.with_registry(|registry| {
            let window = registry
                .window(window)
                .expect("pane parent disappeared");
            (window.sx, window.sy)
        });
        let pane = Box::new(Pane::new(core, window, width, height));
        let key = core.with_registry_mut(|registry| PaneRecordsMut::new(registry).create_pane(pane));

        let scrollbar_style = pane_scrollbar_style(core, OptionOwner::Pane(key));
        let mut palette = ColourPalette::default();
        palette.update_from_options(core, OptionOwner::Pane(key));
        core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(key)
                .expect("new pane disappeared");
            pane.scrollbar_style = scrollbar_style;
            pane.palette = palette;
            pane.base_mut()
                .init(core, width, height, history_limit);
        });
        // The cursor lookup re-enters the registry; no pane borrow crosses it.
        window_pane_default_cursor(core, key);
        let hostname = nix::unistd::gethostname().map(|hostname| hostname.into_vec());
        core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(key)
                .expect("new pane disappeared");
            pane.status_screen
                .init(core, 1, 1, 0);
            if let Ok(hostname) = &hostname {
                pane.base_mut()
                    .set_title(hostname, false);
            }
        });
        key
    }

    pub(super) fn release_pane(&self, key: PaneKey, source: &[u8]) {
        let (id, references) = self
            .core
            .with_registry_mut(|registry| {
                let references = registry
                    .unpin_pane(key)
                    .expect("failed to unpin pane");
                (
                    registry
                        .pane(key)
                        .expect("unpinned pane disappeared")
                        .id,
                    references,
                )
            });
        crate::log_debug!("window_pane_remove_ref: %{} {}, now {}", id.get(), LogBytes::new(source), references);
        if references == 0 {
            self.core
                .try_defer_free(DeferredFree::Pane(key))
                .unwrap_or_else(|_| crate::fatalx!("out of memory"));
        }
    }

    fn free_pane_modes(&self, pane_key: PaneKey) {
        loop {
            let id = self
                .core
                .with_registry_mut(|registry| {
                    let pane = registry.pane_mut(pane_key)?;
                    let id = pane.current_mode_id()?;
                    pane.remove_mode_from_stack(0);
                    Some(id)
                });
            let Some(id) = id else { return };
            release_mode_entry(self.core, id);
        }
    }

    /// Detaches identity before reentrant cleanup, retaining storage until endpoint closure completes.
    pub(super) fn destroy_pane(&self, key: PaneKey) {
        let core = self.core;
        window_pane_wait_finish(core, key);
        spawn_editor_finish(core, key);
        core.with_registry_mut(|registry| {
            registry.detach_pane_index(key);
            registry
                .pane_mut(key)
                .expect("destroyed pane disappeared")
                .flags
                .insert(PaneFlags::DESTROYED);
        });
        // Parent-facing callbacks and timers must finish while the window is alive.
        window_pane_clear_prompt(core, key);
        self.free_pane_modes(key);
        let parser = core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(key)
                .expect("destroyed pane disappeared");
            screen_write_clear_dirty(Some(pane));
            pane.ictx
                .take()
        });
        drop(parser);
        core.remove_deadline_owner(DeadlineOwner::Pane(key));
        core.with_registry_mut(|registry| {
            registry
                .pane_mut(key)
                .expect("destroyed pane disappeared")
                .clear_pending_resizes()
        });
        match self.enqueue_pane_lifecycle(key, PaneCloseAction::Reclaim) {
            PaneLifecycleResult::Ready => self.finish_pane_destroy(key),
            PaneLifecycleResult::Pending | PaneLifecycleResult::Busy => {}
        }
    }

    pub(super) fn finish_pane_destroy(&self, key: PaneKey) {
        self.release_pane(key, b"window_pane_destroy");
    }

    pub(crate) fn reclaim_pane(&self, key: PaneKey) {
        let core = self.core;
        let (pane_id, references) = core.with_registry(|registry| {
            let pane = registry
                .pane(key)
                .expect("pane disappeared before reclaim");
            (
                pane.id,
                registry
                    .pane_pins(key)
                    .expect("pane disappeared before reclaim"),
            )
        });
        crate::log_debug!("pane %{} freed ({} references)", pane_id.get(), references);
        if references != 0 {
            return;
        }
        let Some(mut owner) = core.with_registry_mut(|registry| registry.remove_pane(key)) else {
            crate::fatalx!("failed to remove pane root");
        };
        let parent = owner.window;
        owner
            .status_screen
            .free();
        owner
            .base_mut()
            .free();
        owner
            .border_status_line
            .expanded = None;
        drop(owner);
        if let Some(window_key) = parent {
            let destroyed = core.with_registry(|registry| {
                registry
                    .window_storage(window_key)
                    .expect("pane parent storage must outlive pane")
                    .destroyed
            });
            if destroyed {
                core.windows()
                    .reclaim_window_storage(window_key);
            }
        }
    }

    pub(super) fn enqueue_pane_lifecycle(&self, key: PaneKey, action: PaneCloseAction) -> PaneLifecycleResult {
        self.core
            .with_registry_mut(|registry| PaneRecordsMut::new(registry).enqueue_pane_lifecycle(key, action))
    }

    pub(super) fn finish_pane_close_set(&self, close: PaneCloseSet) {
        let endpoints = self
            .core
            .with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(close.pane)
                    .expect("closing pane disappeared");
                close.take_closed_endpoints(pane)
            });
        drop(endpoints);
    }

    pub(super) fn step_pane_lifecycle(
        &self,
        key: PaneKey,
        io: &mut IoContext<'_>,
    ) -> Option<PaneLifecycleCompletion> {
        let mut close = self
            .core
            .with_registry_mut(|registry| {
                let pane = registry.pane_mut(key)?;
                let pending = pane
                    .pending_lifecycle
                    .as_mut()?;
                assert_eq!(key, pending.pane, "pane lifecycle key mismatch");
                let close = pending
                    .close
                    .take()
                    .expect("active pane lifecycle must retain its close set");
                Some(close)
            })?;
        let step = close.step(io);
        let outcome = match step {
            Ok(CoreStep::Complete) => (true, true),
            Err(error) => {
                if !close.failure_reported {
                    eprintln!("pane endpoint close failed: {error:?}");
                    close.failure_reported = true;
                }
                self.restore_pane_close_set(key, close);
                return None;
            }
        };
        let action = self
            .core
            .with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(key)
                    .expect("completed pane disappeared");
                let pending = pane
                    .pending_lifecycle
                    .as_mut()
                    .expect("completed pane lifecycle disappeared");
                pending
                    .action
                    .take()
                    .expect("completed pane lifecycle lost its action")
            });
        let (release_endpoints, close_succeeded) = outcome;
        Some(PaneLifecycleCompletion {
            pane: key,
            close,
            release_endpoints,
            close_succeeded,
            action,
        })
    }

    fn restore_pane_close_set(&self, key: PaneKey, close: PaneCloseSet) {
        self.core
            .with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(key)
                    .expect("closing pane disappeared");
                let pending = pane
                    .pending_lifecycle
                    .as_mut()
                    .expect("pane lifecycle disappeared during close");
                pending.close = Some(close);
            });
    }

    pub(super) fn finish_destroyed_pane_lifecycle(&self, key: PaneKey, io: &mut IoContext<'_>) {
        let pending = self
            .core
            .with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(key)
                    .expect("destroyed pane disappeared");
                let pending = pane
                    .pending_lifecycle
                    .take()
                    .expect("destroyed pane lifecycle must remain owner-visible");
                pending.into_inner()
            });
        for action in pending.queued {
            match action {
                PaneCloseAction::Respawn(request) => {
                    let _ = cancel_respawn_request(request, io);
                }
                PaneCloseAction::PipeCommand(request) => {
                    let _ = cancel_pipe_pane_request(request, io);
                }
                PaneCloseAction::ServerDestroy {
                    ..
                }
                | PaneCloseAction::Reclaim
                | PaneCloseAction::PipeClose => {}
            }
        }
        self.finish_pane_destroy(key);
    }

    pub(crate) fn pane_border_lines(&self, key: PaneKey) -> PaneBorderLines {
        let owner = self
            .core
            .with_registry(|registry| {
                let pane = registry
                    .pane(key)
                    .expect("pane disappeared");
                let window_key = pane
                    .window_key()
                    .expect("pane has no window");
                let window = registry
                    .window_storage(window_key)
                    .expect("pane window disappeared");
                if pane.is_floating(&window.layout) {
                    OptionOwner::Pane(key)
                } else {
                    OptionOwner::Window(window_key)
                }
            });
        PaneBorderLines(
            self.core
                .options(owner)
                .number(b"pane-border-lines") as u32,
        )
    }

    pub(crate) fn pane_status(&self, key: PaneKey) -> PaneStatus {
        let (window_key, floating, hide_status) = self
            .core
            .with_registry(|registry| {
                let pane = registry
                    .pane(key)
                    .expect("pane disappeared");
                let window_key = pane
                    .window_key()
                    .expect("pane has no window");
                let window = registry
                    .window_storage(window_key)
                    .expect("pane window disappeared");
                let hide = pane
                    .flags
                    .contains(PaneFlags::ZOOMED)
                    && pane
                        .current_mode_descriptor()
                        .is_some_and(|mode| mode.flags & WINDOW_MODE_HIDE_PANE_STATUS != 0);
                (window_key, pane.is_floating(&window.layout), hide)
            });
        if hide_status {
            return PaneStatus::Off;
        }
        if !floating {
            return self
                .core
                .window_pane_status(window_key);
        }
        if self.pane_border_lines(key) == PaneBorderLines::PANE_LINES_NONE {
            return PaneStatus::Off;
        }
        PaneStatus::from_option(
            self.core
                .options(OptionOwner::Pane(key))
                .number(b"pane-border-status"),
            true,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod title {
        /// Given the system hostname, when creating a pane, then its initial title uses the same bytes.
        #[test]
        fn new_pane_title_matches_the_kernel_hostname() {
            // Given
            let mut hostname = std::fs::read("/proc/sys/kernel/hostname").unwrap();
            assert_eq!(hostname.pop(), Some(b'\n'));
            let fixture = crate::terminal::input::test_support::PaneFixture::new(0);
            // When / Then
            fixture
                .core()
                .with_registry(|registry| {
                    let pane = registry
                        .pane(fixture.pane())
                        .unwrap();
                    let mut expected = crate::terminal::screen::Screen::default();
                    expected.set_title(&hostname, false);
                    assert_eq!(
                        pane.base()
                            .title,
                        expected.title,
                        "hostname title bytes changed"
                    );
                });
        }

        /// Given non-UTF-8 hostname bytes, when used as a title, then screen validation preserves the old title.
        #[test]
        fn non_utf8_hostname_bytes_do_not_replace_a_valid_title() {
            // Given
            let mut screen = crate::terminal::screen::Screen::default();
            assert!(screen.set_title(b"existing", false));
            // When / Then
            assert!(!screen.set_title(b"host-\xff", false));
            assert_eq!(screen.title, b"existing");
        }
    }

    mod teardown {
        use super::*;

        /// Given a pane prompt, when destroyed, then cleanup can re-enter after the destroyed flag commits.
        #[test]
        fn prompt_cleanup_observes_destroyed_storage_and_no_public_identity() {
            // Given
            let core = crate::app::core::test_core();
            let pane = core.with_registry_mut(|registry| {
                let mut pane = Box::new(Pane::empty());
                pane.model = Some(core.handle());
                PaneRecordsMut::new(registry).create_pane(pane)
            });
            let cleaned = Rc::new(std::cell::Cell::new(false));
            let seen = Rc::clone(&cleaned);
            let cleanup = core.cleanup_token();
            let prompt = prompt_create(
                &core,
                crate::ui::prompt::PromptOptions {
                    callbacks: Some(PromptCallbacks {
                        input: None,
                        on_free: Some(Box::new(move || {
                            let core = cleanup
                                .upgrade()
                                .unwrap();
                            core.with_registry(|registry| {
                                let owner = registry
                                    .pane(pane)
                                    .unwrap();
                                assert!(
                                    owner
                                        .flags
                                        .contains(PaneFlags::DESTROYED),
                                    "destroyed flag precedes cleanup"
                                );
                                assert_eq!(
                                    registry.pane_key_by_id(owner.id),
                                    None,
                                    "identity detaches before cleanup"
                                );
                                assert!(
                                    owner
                                        .prompt
                                        .is_none(),
                                    "prompt ownership is released before cleanup"
                                );
                            });
                            seen.set(true);
                        })),
                    }),
                    ..Default::default()
                },
            );
            core.with_registry_mut(|registry| {
                registry
                    .pane_mut(pane)
                    .unwrap()
                    .prompt = Some(prompt)
            });

            // When
            Panes::new(&core).destroy_pane(pane);

            // Then
            assert!(cleaned.get(), "cleanup must run once during teardown");
            assert_eq!(
                core.with_registry(|registry| registry.pane_pins(pane)),
                Some(1),
                "the close barrier retains storage"
            );
            assert!(
                core.with_registry(|registry| registry
                    .pane(pane)
                    .unwrap()
                    .pending_lifecycle
                    .is_some()),
                "reclaim waits for lifecycle dispatch"
            );
        }
    }
}
