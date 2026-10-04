use super::*;
use crate::mux::spawn::SpawnFlags;
use crate::terminal::input_keys::UnencodableKey;
use crate::terminal::screen::DefaultCursor;
use smallvec::SmallVec;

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

    /// Detaches editor ownership before reading its file or invoking its reentrant completion callback.
    pub(crate) fn finish_editor(&self, pane_key: PaneKey) {
        let editor = self
            .core
            .with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(pane_key)
                    .expect("editor pane must be live");
                let state = pane
                    .editor_mut()
                    .take()?;
                Some((state, pane.flags(), pane.exit_status()))
            });
        if let Some((state, flags, exit_status)) = editor {
            state.finish(self.core, flags, exit_status);
        }
    }

    pub(crate) fn add(
        &self,
        window: WindowKey,
        other: Option<PaneKey>,
        history_limit: u32,
        flags: SpawnFlags,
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
            window.bump_redraw_scene_generation();
        });
        pane
    }

    pub(super) fn create_pane(&self, window: WindowKey, history_limit: u32) -> PaneKey {
        let core = self.core;
        let size = core.with_registry(|registry| {
            let window = registry
                .window(window)
                .expect("pane parent disappeared");
            window.size()
        });
        let crate::geometry::Size {
            width,
            height,
        } = size;
        let pane = Box::new(Pane::new(core, window, width, height));
        let key = core.with_registry_mut(|registry| PaneRecordsMut::new(registry).create_pane(pane));

        let scrollbar_style = pane_scrollbar_style(core, OptionOwner::Pane(key));
        let mut palette = ColourPalette::default();
        palette.update_from_options(core, OptionOwner::Pane(key));
        core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(key)
                .expect("new pane disappeared");
            pane.set_scrollbar_style(scrollbar_style);
            *pane.colour_palette_mut() = palette;
            pane.base_mut()
                .init(core, width, height, history_limit);
        });
        // The cursor lookup re-enters the registry; no pane borrow crosses it.
        self.default_cursor(key);
        let system = rustix::system::uname();
        core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(key)
                .expect("new pane disappeared");
            pane.status_screen_mut()
                .init(core, 1, 1, 0);
            pane.base_mut()
                .set_title(
                    system
                        .nodename()
                        .to_bytes(),
                    false,
                );
        });
        key
    }

    /// Resolves control colour, live pane style and attached clients in upstream priority order.
    pub(crate) fn background(&self, key: PaneKey) -> i32 {
        let core = self.core;
        if let Some(colour) = core.with_registry(|registry| {
            registry
                .pane(key)
                .expect("theme pane disappeared")
                .control_colour(registry, ColourComponent::Background)
        }) {
            return colour.into();
        }
        let default_cell = TtyPaneStyle::new(core, key)
            .colours()
            .0;
        if !default_cell
            .background
            .is_default_or_terminal()
        {
            return default_cell
                .background
                .into();
        }
        core.with_registry(|registry| {
            registry
                .pane(key)
                .expect("theme pane disappeared")
                .client_colour(registry, ColourComponent::Background)
        })
        .map_or(-1, i32::from)
    }

    /// Applies inherited cursor defaults to the currently visible pane or mode screen.
    pub(crate) fn default_cursor(&self, key: PaneKey) {
        let cursor = DefaultCursor::read(
            self.core
                .options(OptionOwner::Pane(key)),
        );
        self.core
            .with_registry_mut(|registry| {
                registry
                    .pane_mut(key)
                    .expect("cursor pane disappeared")
                    .with_screen_mut(|screen| {
                        screen.apply_default_cursor(cursor);
                    });
            });
    }

    fn synchronized_panes(&self, source: PaneKey) -> SmallVec<[PaneKey; 8]> {
        self.core
            .with_registry(|registry| {
                let source_pane = registry
                    .pane(source)
                    .expect("input source disappeared");
                let parent = source_pane
                    .window_key()
                    .expect("input source has no window");
                let window = registry
                    .window_storage(parent)
                    .expect("input window disappeared");
                window
                    .pane_keys()
                    .filter(|&key| {
                        let candidate = registry
                            .pane(key)
                            .expect("ordered pane disappeared");
                        key != source
                            && candidate
                                .current_mode_id()
                                .is_none()
                            && candidate
                                .descriptor()
                                .is_some()
                            && !candidate
                                .flags()
                                .contains(PaneFlags::INPUTOFF)
                            && candidate.is_visible(window)
                    })
                    .collect()
            })
    }

    fn copy_paste(&self, source: PaneKey, bytes: &[u8]) {
        for key in self.synchronized_panes(source) {
            if option_number(self.core, OptionOwner::Pane(key), b"synchronize-panes") != 0 {
                log_window_pane_input("window_pane_copy_paste", bytes);
                self.core
                    .with_registry_mut(|registry| {
                        let pane = registry
                            .pane_mut(key)
                            .expect("synchronized pane disappeared");
                        pane.write(bytes);
                    });
            }
        }
    }

    /// Pastes application bytes, then fans them out to eligible synchronized peers.
    pub(crate) fn paste(&self, pane_key: PaneKey, key: Key, bytes: &[u8]) {
        let core = self.core;
        let accepts_paste = core.with_registry(|registry| {
            let pane = registry
                .pane(pane_key)
                .expect("paste pane disappeared");
            if pane
                .current_mode_id()
                .is_some()
                || pane
                    .descriptor()
                    .is_none()
                || pane
                    .flags()
                    .contains(PaneFlags::INPUTOFF)
            {
                return false;
            }
            // With no mode installed, the selected screen is the pane-owned base screen.
            !(key.is_paste()
                && !pane
                    .base()
                    .mode()
                    .contains(ScreenMode::BRACKET_PASTE))
        });
        if !accepts_paste {
            return;
        }
        log_window_pane_input("window_pane_paste", bytes);
        core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(pane_key)
                .expect("paste pane disappeared");
            pane.write(bytes);
        });
        if option_number(core, OptionOwner::Pane(pane_key), b"synchronize-panes") != 0 {
            self.copy_paste(pane_key, bytes);
        }
    }

    /// Routes a key to the current mode or application, synchronizing only non-mouse application keys.
    pub(crate) fn send_key(&self, pane_key: PaneKey, mut args: ModeKeyArgs<'_>) -> Result<(), UnencodableKey> {
        let core = self.core;
        let key = args.key;
        if key.is_mouse()
            && args
                .mouse
                .is_none()
        {
            return Err(UnencodableKey);
        }
        let (mode_id, accepts_input) = core.with_registry(|registry| {
            let pane = registry
                .pane(pane_key)
                .expect("key routing pane disappeared");
            (
                pane.current_mode_id(),
                pane.descriptor()
                    .is_some()
                    && !pane
                        .flags()
                        .contains(PaneFlags::INPUTOFF),
            )
        });
        if let Some(mode_id) = mode_id {
            if !key.is_type(KeyType::MouseMove)
                && args
                    .client
                    .is_some()
            {
                args.key = key.without_flags();
                core.modes()
                    .with_mode(mode_id, |mode| mode.key(args));
            }
            return Ok(());
        }
        if !accepts_input {
            return Ok(());
        }
        input_key_pane(
            core,
            pane_key,
            key,
            args.mouse
                .as_deref(),
        )?;
        if key.is_mouse() {
            return Ok(());
        }
        if option_number(core, OptionOwner::Pane(pane_key), b"synchronize-panes") != 0 {
            for candidate in self.synchronized_panes(pane_key) {
                if option_number(core, OptionOwner::Pane(candidate), b"synchronize-panes") != 0 {
                    let _ = input_key_pane(core, candidate, key, None);
                }
            }
        }
        Ok(())
    }

    /// Sends focus bytes and notifications while hooks still observe the old focus flag.
    pub(crate) fn update_focus(&self, key: Option<PaneKey>) {
        let core = self.core;
        let Some(key) = key else { return };
        let change = core.with_registry(|registry| {
            let pane = registry.pane(key)?;
            if pane
                .flags()
                .contains(PaneFlags::EXITED)
            {
                return None;
            }
            let focused = pane.should_focus(registry);
            if pane
                .flags()
                .contains(PaneFlags::FOCUSED)
                == focused
            {
                crate::log_debug!(
                    "window_pane_update_focus: %{} focus unchanged",
                    pane.id()
                        .get()
                );
                return None;
            }
            crate::log_debug!(
                "window_pane_update_focus: %{} focus {}",
                pane.id()
                    .get(),
                if focused { "in" } else { "out" }
            );
            Some((
                focused,
                pane.window_key()
                    .expect("focus pane has a window"),
            ))
        });
        let Some((focused, window)) = change else { return };
        core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(key)
                .expect("focus pane disappeared");
            if pane
                .base()
                .mode()
                .contains(ScreenMode::FOCUS_EVENTS)
            {
                // This only queues endpoint bytes; no pane or mode callback is dispatched.
                pane.write(if focused { b"\x1B[I" } else { b"\x1B[O" });
            }
        });
        let payload = pane_notification_data(core, key, window);
        core.events()
            .fire(if focused {
                Notification::PaneFocusIn(payload)
            } else {
                Notification::PaneFocusOut(payload)
            });
        // Focus hooks must run before this commit, matching tmux.
        core.with_registry_mut(|registry| {
            if let Some(pane) = registry.pane_mut(key) {
                pane.set_flags(PaneFlags::FOCUSED, focused);
            }
        });
    }

    /// Resolves the first available foreground reported by an attached client.
    pub(crate) fn foreground(&self, key: PaneKey) -> i32 {
        self.core
            .with_registry(|registry| {
                registry
                    .pane(key)
                    .expect("theme pane disappeared")
                    .client_colour(registry, ColourComponent::Foreground)
            })
            .map_or(-1, i32::from)
    }

    /// Resolves the pane's control foreground only while a control client is active.
    pub(crate) fn control_foreground(&self, key: PaneKey) -> i32 {
        self.core
            .with_registry(|registry| {
                registry
                    .pane(key)
                    .expect("theme pane disappeared")
                    .control_colour(registry, ColourComponent::Foreground)
            })
            .map_or(-1, i32::from)
    }

    /// Uses an unambiguous attached-client theme, otherwise the resolved background brightness.
    pub(crate) fn theme(&self, key: Option<PaneKey>) -> ClientTheme {
        let Some(key) = key else {
            return ClientTheme::THEME_UNKNOWN;
        };
        if let Some(theme) = self
            .core
            .with_registry(|registry| {
                registry
                    .pane(key)
                    .expect("theme pane disappeared")
                    .client_theme(registry)
            })
        {
            return theme;
        }
        match Colour::try_from(self.background(key)) {
            Ok(background) => background.background_theme(),
            Err(_) => ClientTheme::THEME_UNKNOWN,
        }
    }

    /// Sends a pending theme change only to a live pane that requested updates.
    pub(crate) fn send_theme_update(&self, key: PaneKey) {
        let core = self.core;
        let send_update = core.with_registry(|registry| {
            let pane = registry
                .pane(key)
                .expect("theme pane disappeared");
            if pane.has_exited()
                || !pane
                    .flags()
                    .contains(PaneFlags::THEMECHANGED)
            {
                return false;
            }
            pane.with_screen(|screen| {
                screen
                    .mode()
                    .contains(ScreenMode::THEME_UPDATES)
            })
        });
        if !send_update {
            return;
        }
        let theme = self.theme(Some(key));
        core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(key)
                .expect("theme pane disappeared");
            pane.send_theme_update(theme);
        });
    }

    /// Applies only this pane's scrollbar expiry, clearing hover before hiding it.
    pub(crate) fn handle_scrollbar_due(&self, key: PaneKey, due: DueDeadline) {
        if due.owner != DeadlineOwner::Pane(key) || due.kind != DeadlineKind::PaneScrollbar {
            return;
        }
        self.core
            .with_registry_mut(|registry| {
                if let Some(pane) = registry.pane_mut(key) {
                    pane.set_scrollbar_hover(false);
                }
            });
        self.hide_scrollbar(key);
    }

    /// Marks a visible scrollbar for redraw, including its overlay footprint.
    pub(crate) fn redraw_scrollbar(&self, key: PaneKey) {
        let (visible, overlay) = self
            .core
            .with_registry(|registry| {
                let pane = registry
                    .pane(key)
                    .expect("scrollbar pane disappeared");
                let window_key = pane
                    .window_key()
                    .expect("pane has no window");
                let window = registry
                    .window_storage(window_key)
                    .expect("pane window disappeared");
                (pane.scrollbar_visible(window, registry), pane.scrollbar_overlay(window, registry))
            });
        if !visible {
            return;
        }
        self.core
            .with_registry_mut(|registry| {
                registry
                    .pane_mut(key)
                    .expect("scrollbar pane disappeared")
                    .mark_scrollbar_redraw(overlay)
            });
    }

    fn redraw_scrollbar_visibility(&self, key: PaneKey) {
        let window_key = self
            .core
            .with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(key)
                    .expect("scrollbar pane disappeared");
                pane.insert_flags(PaneFlags::REDRAW);
                let window_key = pane
                    .window_key()
                    .expect("pane has no window");
                let window = registry
                    .window_mut(window_key)
                    .expect("pane window disappeared");
                window.bump_redraw_scene_generation();
                window_key
            });
        crate::app::server_actions::ServerActions::new(self.core).redraw_window(window_key);
    }

    /// Arms the inherited timeout only for a currently visible auto-hidden scrollbar.
    pub(crate) fn start_scrollbar_timer(&self, key: PaneKey) {
        let timer = self
            .core
            .with_registry(|registry| {
                let pane = registry.pane(key)?;
                let window_key = pane
                    .window_key()
                    .expect("pane has no window");
                let window = registry
                    .window_storage(window_key)
                    .expect("pane window disappeared");
                if !window.scrollbar_auto_hides() || !pane.scrollbar_auto_visible() {
                    return None;
                }
                Some((OptionOwner::Window(window_key), pane.scrollbar_deadline_order()))
            });
        let Some((window_owner, deadline_order)) = timer else {
            return;
        };
        let delay_milliseconds = option_number(self.core, window_owner, b"pane-scrollbars-timeout") as u32;
        let deadline =
            tokio::time::Instant::now() + std::time::Duration::from_millis(u64::from(delay_milliseconds));
        self.core
            .arm(DeadlineOwner::Pane(key), DeadlineKind::PaneScrollbar, deadline_order, deadline);
    }

    /// Shows an eligible auto-hidden scrollbar and optionally restarts its timeout.
    pub(crate) fn show_scrollbar(&self, key: PaneKey, start_timer: bool) {
        let eligible = self
            .core
            .with_registry(|registry| {
                let pane = registry
                    .pane(key)
                    .expect("scrollbar pane disappeared");
                let window_key = pane
                    .window_key()
                    .expect("pane has no window");
                let window = registry
                    .window_storage(window_key)
                    .expect("pane window disappeared");
                window.scrollbar_auto_hides() && pane.shows_scrollbar(window, registry)
            });
        if !eligible {
            return;
        }
        let changed = self
            .core
            .with_registry_mut(|registry| {
                registry
                    .pane_mut(key)
                    .expect("scrollbar pane disappeared")
                    .set_scrollbar_visible(true)
            });
        self.core
            .disarm(DeadlineOwner::Pane(key), DeadlineKind::PaneScrollbar);
        if start_timer {
            self.start_scrollbar_timer(key);
        }
        if changed {
            self.redraw_scrollbar_visibility(key);
        }
    }

    /// Cancels the timeout and redraws only when a registered pane actually became hidden.
    pub(crate) fn hide_scrollbar(&self, key: PaneKey) {
        self.core
            .disarm(DeadlineOwner::Pane(key), DeadlineKind::PaneScrollbar);
        let changed = self
            .core
            .with_registry_mut(|registry| {
                registry
                    .pane_mut(key)
                    .is_some_and(|pane| pane.set_scrollbar_visible(false))
            });
        if !changed {
            return;
        }
        self.redraw_scrollbar_visibility(key);
    }

    /// Releases retained pane storage, deferring reclamation until the last pin is gone.
    pub(crate) fn release_pane(&self, key: PaneKey, source: &[u8]) {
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
                        .id(),
                    references,
                )
            });
        crate::log_debug!("window_pane_remove_ref: %{} {}, now {}", id.get(), LogBytes::new(source), references);
        if references == 0 {
            self.core
                .defer_free(DeferredFree::Pane(key));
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
            self.core
                .modes()
                .release_entry(id);
        }
    }

    /// Detaches identity before reentrant cleanup, retaining storage until endpoint closure completes.
    pub(super) fn destroy_pane(&self, key: PaneKey) {
        let core = self.core;
        self.finish_wait(key);
        self.finish_editor(key);
        core.with_registry_mut(|registry| {
            registry.detach_pane_index(key);
            registry
                .pane_mut(key)
                .expect("destroyed pane disappeared")
                .insert_flags(PaneFlags::DESTROYED);
        });
        // Parent-facing callbacks and timers must finish while the window is alive.
        window_pane_clear_prompt(core, key);
        self.free_pane_modes(key);
        let parser = core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(key)
                .expect("destroyed pane disappeared");
            pane.sync_dirty_rows_mut()
                .clear();
            pane.take_input_parser()
        });
        drop(parser);
        core.remove_deadline_owner(DeadlineOwner::Pane(key));
        core.with_registry_mut(|registry| {
            registry
                .pane_mut(key)
                .expect("destroyed pane disappeared")
                .clear_pending_resizes()
        });
        self.enqueue_pane_lifecycle(key, PaneCloseAction::Reclaim);
    }

    pub(super) fn finish_pane_destroy(&self, key: PaneKey) {
        self.release_pane(key, b"window_pane_destroy");
    }

    /// Completes the waiting command with the pane's shell-compatible exit status.
    pub(crate) fn finish_wait(&self, key: PaneKey) {
        let core = self.core;
        let completion = core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(key)
                .expect("waiting pane disappeared");
            let item_id = pane.take_wait_item()?;
            let signal = pane.exit_status() & 0x7f;
            let retval = if !pane
                .flags()
                .contains(PaneFlags::STATUSREADY)
            {
                0
            } else if signal == 0 {
                (pane.exit_status() & 0xff00) >> 8
            } else if signal < 127 {
                signal + 128
            } else {
                0
            };
            Some((item_id, retval))
        });
        let Some((item_id, retval)) = completion else { return };
        if !core
            .command_queues()
            .item(item_id)
            .is_current()
        {
            return;
        }
        let client_key = core
            .command_queues()
            .item(item_id)
            .client_key();
        if let Some(client_key) = client_key {
            core.with_registry_mut(|registry| {
                let session = registry
                    .client(client_key)
                    .expect("waiting client disappeared")
                    .session_key();
                if session.is_none_or(|key| {
                    registry
                        .session(key)
                        .is_none()
                }) {
                    registry
                        .client_mut(client_key)
                        .expect("waiting client disappeared")
                        .set_exit_status(retval);
                }
            });
        }
        core.command_queues()
            .continue_item(item_id);
    }

    pub(crate) fn reclaim_pane(&self, key: PaneKey) {
        let core = self.core;
        let (pane_id, references) = core.with_registry(|registry| {
            let pane = registry
                .pane(key)
                .expect("pane disappeared before reclaim");
            (
                pane.id(),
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
        let parent = owner.window_key();
        owner
            .status_screen_mut()
            .free();
        owner
            .base_mut()
            .free();
        owner
            .border_status_line_mut()
            .cache_expanded(None);
        drop(owner);
        if let Some(window_key) = parent {
            let destroyed = core.with_registry(|registry| {
                registry
                    .window_storage(window_key)
                    .expect("pane parent storage must outlive pane")
                    .destroyed()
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

    /// Queues a respawn behind the pane's endpoint close barrier.
    pub(crate) fn request_respawn(&self, key: PaneKey, request: OwnedRespawnRequest) -> PaneLifecycleResult {
        self.enqueue_pane_lifecycle(key, PaneCloseAction::Respawn(request))
    }

    /// Requests pipe closure unless an existing lifecycle already owns the close barrier.
    pub(crate) fn request_pipe_close(&self, key: PaneKey) -> PaneLifecycleResult {
        self.core
            .with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(key)
                    .expect("pipe pane disappeared");
                match pane.pending_lifecycle() {
                    Some(_) => PaneLifecycleResult::Pending,
                    None => pane.enqueue_lifecycle(PaneCloseAction::PipeClose),
                }
            })
    }

    /// Queues a pipe command behind the pane's endpoint close barrier.
    pub(crate) fn request_pipe_command(
        &self,
        key: PaneKey,
        request: OwnedPipePaneRequest,
    ) -> PaneLifecycleResult {
        self.enqueue_pane_lifecycle(key, PaneCloseAction::PipeCommand(request))
    }

    /// Whether the pane or its parent already requires an endpoint close barrier.
    pub(crate) fn respawn_needs_close(&self, key: PaneKey) -> bool {
        self.core
            .with_registry(|registry| PaneRecords::new(registry).pane_respawn_needs_close(key))
    }

    pub(super) fn finish_pane_close_set(&self, close: PaneCloseSet) {
        let endpoints = self
            .core
            .with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(close.pane())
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
                let pending = pane.pending_lifecycle_mut()?;
                let close = pending.take_close();
                assert_eq!(key, close.pane(), "pane lifecycle key mismatch");
                Some(close)
            })?;
        let step = close.step(io);
        let outcome = match step {
            Ok(CoreStep::Complete) => (true, true),
            Err(error) => {
                close.report_failure(&error);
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
                    .pending_lifecycle_mut()
                    .expect("completed pane lifecycle disappeared");
                pending.take_action()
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
                    .pending_lifecycle_mut()
                    .expect("pane lifecycle disappeared during close");
                pending.restore_close(close);
            });
    }

    pub(super) fn finish_destroyed_pane_lifecycle(&self, key: PaneKey, io: &mut IoContext<'_>) {
        let mut pending = self
            .core
            .with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(key)
                    .expect("destroyed pane disappeared");
                pane.take_pending_lifecycle()
                    .expect("destroyed pane lifecycle must remain owner-visible")
            });
        while let Some(action) = pending.next_action() {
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
                if pane.is_floating(window.layout()) {
                    OptionOwner::Pane(key)
                } else {
                    OptionOwner::Window(window_key)
                }
            });
        PaneBorderLines::from_option(
            self.core
                .options(owner)
                .number(b"pane-border-lines"),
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
                    .flags()
                    .contains(PaneFlags::ZOOMED)
                    && pane
                        .current_mode_descriptor()
                        .is_some_and(|mode| {
                            mode.flags
                                .contains(crate::ui::window_panes::WindowPanesFlags::HIDE_PANE_STATUS)
                        });
                (window_key, pane.is_floating(window.layout()), hide)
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

fn log_window_pane_input(operation: &str, bytes: &[u8]) {
    if !crate::app::log::log_enabled() {
        return;
    }
    let visible_length = bytes
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(bytes.len());
    crate::log_debug!("{}: {}", operation, LogBytes(&bytes[..visible_length]));
}

#[cfg(test)]
mod tests {
    use super::*;

    mod focus {
        use super::*;
        use std::cell::Cell as Flag;

        mod notifications {
            use super::*;

            /// A registered, pinned window with one focused pane and no attached client.
            fn focused_pane(core: &CoreState) -> PaneKey {
                core.with_registry_mut(|registry| {
                    let window = Box::new(test_support::window(core, crate::geometry::Size::default()));
                    let window = WindowRegistryMut::new(registry).create_window(window);
                    registry
                        .pin_window(window)
                        .unwrap();
                    let mut pane = Box::new(Pane::new(core, window, 0, 0));
                    pane.insert_flags(PaneFlags::FOCUSED);
                    let pane = PaneRecordsMut::new(registry).create_pane(pane);
                    let parent = registry
                        .window_mut(window)
                        .unwrap();
                    parent.insert_pane_at(0, 0, pane);
                    parent.set_active_key(Some(pane));
                    pane
                })
            }

            /// Given a focused pane without a client, when focus changes, then sinks see the old flag before commit.
            #[test]
            fn sinks_see_the_old_flag_and_can_reenter_the_registry() {
                // Given
                let core = crate::app::core::test_support::test_core();
                let pane = focused_pane(&core);
                let observed = Rc::new(Flag::new(false));
                let seen = Rc::clone(&observed);
                let sink = core
                    .events()
                    .add_sink(b"pane-focus-out", move |context| {
                        context
                            .core()
                            .with_registry(|registry| {
                                let pane = registry
                                    .pane(pane)
                                    .unwrap();
                                seen.set(
                                    pane.flags()
                                        .contains(PaneFlags::FOCUSED),
                                );
                            });
                    });

                // When
                core.panes()
                    .update_focus(Some(pane));

                // Then
                assert!(observed.get(), "the sink must observe the pre-notification focus flag");
                core.with_registry(|registry| {
                    let pane = registry
                        .pane(pane)
                        .unwrap();
                    assert!(
                        !pane
                            .flags()
                            .contains(PaneFlags::FOCUSED)
                    );
                });
                core.events()
                    .remove_sink(sink);
            }

            /// Given an absent or exited pane, when focus is updated, then no notification or flag change occurs.
            #[test]
            fn absent_and_exited_panes_leave_focus_unchanged() {
                // Given
                let core = crate::app::core::test_support::test_core();
                let pane = focused_pane(&core);
                core.with_registry_mut(|registry| {
                    registry
                        .pane_mut(pane)
                        .unwrap()
                        .insert_flags(PaneFlags::EXITED)
                });

                // When
                core.windows()
                    .update_focus(None);
                core.panes()
                    .update_focus(None);
                core.panes()
                    .update_focus(Some(pane));

                // Then
                core.with_registry(|registry| {
                    let pane = registry
                        .pane(pane)
                        .unwrap();
                    assert!(
                        pane.flags()
                            .contains(PaneFlags::FOCUSED)
                    );
                });
            }
        }
    }

    mod lifecycle {
        use super::*;
        use crate::mux::model::ModelRegistry;
        use crate::mux::window::test_support::window_empty;
        use crate::platform::osdep_linux::has_pending_data as pane_descriptor_has_data;

        mod descriptor_data {
            use super::*;
            use std::io::{Read, Write};
            use std::os::fd::AsFd;

            /// Given a live stream, when bytes arrive and are drained, then only unread bytes count as data.
            #[test]
            fn unread_bytes_gate_destruction_but_eof_does_not() {
                // Given
                let (mut reader, mut writer) = std::os::unix::net::UnixStream::pair().unwrap();
                assert!(!pane_descriptor_has_data(reader.as_fd()));
                // When / Then
                writer
                    .write_all(b"\0\xffpayload")
                    .unwrap();
                assert!(pane_descriptor_has_data(reader.as_fd()));
                let mut bytes = [0; 9];
                reader
                    .read_exact(&mut bytes)
                    .unwrap();
                assert_eq!(&bytes, b"\0\xffpayload");
                assert!(!pane_descriptor_has_data(reader.as_fd()));
                drop(writer);
                assert!(!pane_descriptor_has_data(reader.as_fd()), "EOF has no buffered bytes");
            }

            /// Given a regular file, when FIONREAD fails, then the caller treats it as having no pending data.
            #[test]
            fn unsupported_descriptors_have_no_pending_data() {
                // Given
                let file = std::fs::File::open("/dev/null").unwrap();
                // When / Then
                assert!(!pane_descriptor_has_data(file.as_fd()));
            }
        }

        #[test]
        fn pane_registration_and_pins_gate_reclaim() {
            let mut registry = ModelRegistry::new();
            let key = PaneRecordsMut::new(&mut registry).create_pane(Box::new(Pane::empty()));
            assert_eq!(registry.pane_key_by_id(PaneId::new(0)), Some(key));
            assert_eq!(
                registry
                    .pane(key)
                    .unwrap()
                    .model_key(),
                key
            );
            assert_eq!(registry.pin_pane(key), Ok(2));
            assert!(
                registry
                    .remove_pane(key)
                    .is_none()
            );
            assert_eq!(registry.unpin_pane(key), Ok(1));
            assert!(
                registry
                    .remove_pane(key)
                    .is_none()
            );
            assert_eq!(registry.unpin_pane(key), Ok(0));
            assert!(
                registry
                    .remove_pane(key)
                    .is_some()
            );
        }

        mod placement {
            use super::*;

            /// Given three panes, when placement flags choose a neighbor or edge, then pane order follows that rule.
            #[test]
            fn placement_flags_choose_neighbor_or_window_edge() {
                // Given
                for (flags, expected_index) in [
                    (SpawnFlags::empty(), 2),
                    (SpawnFlags::BEFORE, 1),
                    (SpawnFlags::FULLSIZE, 3),
                    (SpawnFlags::FULLSIZE | SpawnFlags::BEFORE, 0),
                    (SpawnFlags::FLOATING, 3),
                    (SpawnFlags::FLOATING | SpawnFlags::BEFORE, 1),
                ] {
                    let core = crate::app::core::test_support::test_core();
                    let (window, left, right) = crate::mux::layout::test_support::split_window(&core, 80, 24);
                    let third = core
                        .panes()
                        .add(window, None, 0, SpawnFlags::FULLSIZE);
                    let panes = [left, right, third];

                    // When
                    let added = core
                        .panes()
                        .add(window, Some(panes[1]), 0, flags);

                    // Then
                    core.with_registry(|registry| {
                        let window = registry
                            .window(window)
                            .unwrap();
                        let mut expected = panes.to_vec();
                        expected.insert(expected_index, added);
                        assert_eq!(window.panes(), expected, "flags {flags:?}");
                        let z_index = usize::from(!flags.contains(SpawnFlags::FLOATING)) * 3;
                        assert_eq!(window.z_order()[z_index], added, "flags {flags:?}");
                    });
                }
            }

            /// Given a modal pane, when another floating pane is added, then it stacks immediately below the modal.
            #[test]
            fn floating_panes_stack_below_the_modal_pane() {
                // Given
                let core = crate::app::core::test_support::test_core();
                let (window, tiled, right) = crate::mux::layout::test_support::split_window(&core, 80, 24);
                let modal = core
                    .panes()
                    .add(window, Some(tiled), 0, SpawnFlags::FLOATING);
                core.with_registry_mut(|registry| {
                    registry
                        .window_mut(window)
                        .unwrap()
                        .begin_modal(modal)
                });

                // When
                let added = core
                    .panes()
                    .add(window, Some(tiled), 0, SpawnFlags::FLOATING);

                // Then
                core.with_registry(|registry| {
                    let window = registry
                        .window(window)
                        .unwrap();
                    assert_eq!(window.panes(), [tiled, right, modal, added]);
                    assert_eq!(window.z_order(), [modal, added, tiled, right]);
                });
            }
        }

        #[test]
        fn losing_modal_pane_restores_history_and_commits_changed_flag() {
            let mut registry = ModelRegistry::new();
            let window_key = registry
                .window_registry_mut()
                .create_window(Box::new(window_empty()));
            let previous = PaneRecordsMut::new(&mut registry).create_pane(Box::new(Pane::empty()));
            let modal = PaneRecordsMut::new(&mut registry).create_pane(Box::new(Pane::empty()));
            PaneRecordsMut::new(&mut registry).insert_pane_order(
                window_key,
                previous,
                None,
                SpawnFlags::empty(),
            );
            PaneRecordsMut::new(&mut registry).insert_pane_order(
                window_key,
                modal,
                Some(previous),
                SpawnFlags::FLOATING,
            );
            let window = registry
                .window_mut(window_key)
                .unwrap();
            window.set_active_key(Some(previous));
            window.begin_modal(modal);
            window.set_active_key(Some(modal));
            window
                .last_panes_mut()
                .extend([modal, previous]);
            window.push_zoom_target(true, true, Some(modal));
            assert_eq!(
                PaneRecordsMut::new(&mut registry).lose_pane(window_key, modal, Some(previous), None),
                Some(previous)
            );
            let window = registry
                .window(window_key)
                .unwrap();
            assert_eq!(window.active_key(), Some(previous));
            assert_eq!(window.modal_key(), None);
            assert_eq!(window.modal_last_key(), None);
            assert_eq!(window.was_zoomed_key(), None);
            assert!(
                window
                    .last_panes()
                    .is_empty()
            );
            let pane = registry
                .pane(previous)
                .unwrap();
            assert!(
                pane.flags()
                    .contains(PaneFlags::CHANGED)
            );
        }

        #[test]
        fn pending_pane_keeps_destroyed_window_storage_but_not_identity() {
            crate::mux::window::tests::pending_pane_keeps_destroyed_window_storage_but_not_identity();
        }
    }

    mod scrollbar {
        use super::*;

        mod scheduling {
            use super::*;

            /// Given a visible auto-hidden scrollbar, when restarted, then only its eligible pane timer is armed.
            #[test]
            fn restarting_arms_only_visible_auto_hidden_scrollbars() {
                // Given
                let runtime = crate::runtime::build_current_thread().unwrap();
                let _entered = runtime.enter();
                let core = crate::app::core::test_support::test_core();
                let pane = test_support::pane(&core, crate::geometry::Size::default());
                let window = core.with_registry_mut(|registry| {
                    let pane = registry
                        .pane_mut(pane)
                        .unwrap();
                    pane.set_scrollbar_visible(true);
                    let window = pane
                        .window_key()
                        .unwrap();
                    let owner = registry
                        .window_mut(window)
                        .unwrap();
                    owner.set_scrollbar(ScrollbarMode::AutoHide, ScrollbarPosition::Right);
                    owner
                        .options_mut()
                        .set_number(b"pane-scrollbars-timeout", 250);
                    window
                });
                let owner = DeadlineOwner::Pane(pane);

                // When / Then
                for _ in 0..2 {
                    core.panes()
                        .start_scrollbar_timer(pane);
                    assert!(core.is_armed(owner, DeadlineKind::PaneScrollbar), "visible scrollbar timer");
                }
                core.disarm(owner, DeadlineKind::PaneScrollbar);
                core.with_registry_mut(|registry| {
                    registry
                        .pane_mut(pane)
                        .unwrap()
                        .set_scrollbar_visible(false)
                });
                core.panes()
                    .start_scrollbar_timer(pane);
                assert!(!core.is_armed(owner, DeadlineKind::PaneScrollbar), "hidden scrollbar has no timer");
                core.with_registry_mut(|registry| {
                    registry
                        .pane_mut(pane)
                        .unwrap()
                        .set_scrollbar_visible(true);
                    registry
                        .window_mut(window)
                        .unwrap()
                        .set_scrollbar(ScrollbarMode::On, ScrollbarPosition::Right);
                });
                core.panes()
                    .start_scrollbar_timer(pane);
                assert!(!core.is_armed(owner, DeadlineKind::PaneScrollbar), "reserved scrollbar has no timer");
            }
        }
    }

    mod theme {
        use super::*;
        use crate::terminal::input::test_support::PaneFixture;

        mod resolution {
            use super::*;

            /// Given no attached clients, when colours are queried, then only an explicit style supplies background.
            #[test]
            fn explicit_background_determines_theme_without_clients() {
                // Given
                let runtime = crate::runtime::build_current_thread().unwrap();
                let _entered = runtime.enter();
                let fixture = PaneFixture::new(0);
                let core = fixture.core();
                let key = fixture.pane();

                // When / Then
                assert_eq!(
                    core.panes()
                        .foreground(key),
                    -1,
                    "no reported foreground"
                );
                assert_eq!(
                    core.panes()
                        .control_foreground(key),
                    -1,
                    "no control foreground"
                );
                assert_eq!(
                    core.panes()
                        .theme(None),
                    ClientTheme::THEME_UNKNOWN,
                    "no pane"
                );
                for (style, background, theme) in [
                    (b"bg=black".as_slice(), 0, ClientTheme::THEME_DARK),
                    (b"bg=white".as_slice(), 7, ClientTheme::THEME_LIGHT),
                ] {
                    core.with_registry_mut(|registry| {
                        let pane = registry
                            .pane_mut(key)
                            .unwrap();
                        pane.options_mut()
                            .set_string(b"window-style", style, false);
                        pane.insert_flags(PaneFlags::STYLECHANGED);
                    });
                    assert_eq!(
                        core.panes()
                            .background(key),
                        background,
                        "explicit background {style:?}"
                    );
                    assert_eq!(
                        core.panes()
                            .theme(Some(key)),
                        theme,
                        "background theme {style:?}"
                    );
                }
            }

            /// Given theme updates disabled, when a change is pending, then no reply is emitted or change consumed.
            #[test]
            fn disabled_updates_keep_the_pending_change() {
                // Given
                let runtime = crate::runtime::build_current_thread().unwrap();
                let _entered = runtime.enter();
                let fixture = PaneFixture::new(0);
                fixture
                    .core()
                    .with_registry_mut(|registry| {
                        registry
                            .pane_mut(fixture.pane())
                            .unwrap()
                            .insert_flags(PaneFlags::THEMECHANGED);
                    });

                // When
                fixture
                    .core()
                    .panes()
                    .send_theme_update(fixture.pane());

                // Then
                assert!(
                    fixture
                        .replies()
                        .is_empty(),
                    "disabled theme replies"
                );
                fixture
                    .core()
                    .with_registry(|registry| {
                        let pane = registry
                            .pane(fixture.pane())
                            .unwrap();
                        assert!(
                            pane.flags()
                                .contains(PaneFlags::THEMECHANGED)
                        );
                    });
            }
        }
    }

    mod title {
        /// Given the system hostname, when creating a pane, then its initial title uses the same bytes.
        #[test]
        fn new_pane_title_matches_the_kernel_hostname() {
            // Given
            let mut hostname = std::fs::read("/proc/sys/kernel/hostname").unwrap();
            assert_eq!(hostname.pop(), Some(b'\n'));
            let fixture = crate::terminal::input::test_support::PaneFixture::new(0);
            let core = fixture.core();
            let expected = crate::app::tmux::clean_name(core.utf8(), &hostname, false).unwrap();
            // When / Then
            core.with_registry(|registry| {
                let pane = registry
                    .pane(fixture.pane())
                    .unwrap();
                assert_eq!(
                    pane.base()
                        .title(),
                    expected,
                    "hostname title bytes changed"
                );
            });
        }

        /// Given non-UTF-8 hostname bytes, when used as a title, then screen validation preserves the old title.
        #[test]
        fn non_utf8_hostname_bytes_do_not_replace_a_valid_title() {
            // Given
            let fixture = crate::terminal::input::test_support::PaneFixture::new(0);
            fixture
                .core()
                .with_registry_mut(|registry| {
                    let screen = registry
                        .pane_mut(fixture.pane())
                        .unwrap()
                        .base_mut();
                    assert!(screen.set_title(b"existing", false));
                    // When / Then
                    assert!(!screen.set_title(b"host-\xff", false));
                    assert_eq!(screen.title(), b"existing");
                });
        }
    }

    mod teardown {
        use super::*;

        /// Given a pane prompt, when destroyed, then cleanup can re-enter after the destroyed flag commits.
        #[test]
        fn prompt_cleanup_observes_destroyed_storage_and_no_public_identity() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let pane = test_support::pane(&core, crate::geometry::Size::default());
            let cleaned = Rc::new(std::cell::Cell::new(false));
            let seen = Rc::clone(&cleaned);
            let cleanup = core.cleanup_token();
            let prompt = Prompt::new(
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
                                        .flags()
                                        .contains(PaneFlags::DESTROYED),
                                    "destroyed flag precedes cleanup"
                                );
                                assert_eq!(
                                    registry.pane_key_by_id(owner.id()),
                                    None,
                                    "identity detaches before cleanup"
                                );
                                assert!(
                                    owner
                                        .prompt()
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
                let data = Rc::new(PanePrompt::new(None, PromptKind::PROMPT_TYPE_INVALID));
                registry
                    .pane_mut(pane)
                    .unwrap()
                    .install_prompt(prompt, data)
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
                    .pending_lifecycle()
                    .is_some()),
                "reclaim waits for lifecycle dispatch"
            );
        }
    }
}
