use super::Key;
use super::pane_close_set::{PaneCloseAction, PaneCloseSet};
use super::pane_records::PaneRecords;
use super::pipe_command_request::PipeCommandRequest;
use super::{Pane, PaneFlags, PaneLifecycleResult, PaneRecordsMut, PaneStatus};
use crate::config::options::OptionOwner;
use crate::config::palette::{PANE_COLOURS, update_palette};
use crate::emulator::PaneScreens;
use crate::emulator::screen::ScreenMode;
use crate::emulator::screen_resources::ScreenResources;
use crate::emulator::screen_write::screen_write_stop_sync;
use crate::emulator::writer_borrow::WriterBorrow;
use crate::kernel::border::PaneBorderLines;
use crate::kernel::colour::ColourPalette;
use crate::kernel::invalidation::Invalidation;
use crate::kernel::model_key::{PaneKey, WindowKey};
use crate::kernel::pane_id::PaneId;
use crate::kernel::queue_item::QueueItemId;
use crate::kernel::style::Style;
use crate::kernel::theme::ClientTheme;
use crate::kernel::{DeferredFree, PaneModeFacts};
use crate::mux::options::OptionViews;
use crate::mux::spawn::OwnedRespawnRequest;
use crate::mux::{MuxBorrow, MuxEffect, MuxEffects};
use crate::platform::log::LogBytes;
use crate::runtime::{DeadlineKind, DeadlineOwner, DueDeadline, EndpointReadyQueue, IoResources};

/// Owned barrier outcome and continuation detached for execution outside registry borrows.
/// The pane still retains the remaining FIFO; release selected endpoint fields before executing
/// the action when `release_endpoints` is set, then advance or cancel the owner lifecycle.
pub struct PaneLifecycleCompletion {
    pub pane: PaneKey,
    pub close: PaneCloseSet,
    pub release_endpoints: bool,
    pub close_succeeded: bool,
    pub action: PaneCloseAction,
}

/// Resize dimensions captured by the original transition, independent of later mode callbacks.
pub struct PaneResizeFacts {
    pub pane: PaneKey,
    pub window: WindowKey,
    pub size: Size,
    pub old_size: Size,
}

/// Reclaimable model and companions detached together; the caller owns their explicit release order.
pub struct ReclaimedPane {
    pub owner: Box<Pane>,
    pub process: Option<PaneProcessRecord>,
    pub screens: Option<PaneScreens>,
}

impl ReclaimedPane {
    /// Port of `window_pane_free()`: frees screens before retiring presentation or process ownership.
    pub fn free_screens(&mut self) {
        if let Some(screens) = self
            .screens
            .as_mut()
        {
            screens
                .status_screen_mut()
                .free();
            screens
                .base_mut()
                .free();
        }
    }
}

/// A registered pane awaiting its scrollbar style, screen initialization and window ordering.
/// Returned by [`Panes::register_pane`] and consumed by [`Panes::finish_pane`].
pub struct NewPane {
    key: PaneKey,
    window: WindowKey,
    anchor: Option<PaneKey>,
    size: Size,
    history_limit: u32,
    flags: SpawnFlags,
}

impl NewPane {
    /// The new pane's key; its option chain is already initialized.
    pub fn key(&self) -> PaneKey {
        self.key
    }
}
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::geometry::Size;
use crate::mux::spawn::SpawnFlags;
use crate::platform::log::log_enabled;
use crate::process::EditorFile;
use crate::process::PaneIo;
use crate::process::PaneProcessRecord;
use nix::sys::signal::Signal;
use smallvec::SmallVec;
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

/// Pane data steps over live mux segments; registry borrows end before callbacks and I/O.
/// Borrows rather than owns the data or panes. Ports tmux `window.c` operations with explicit
/// parent/key lookups; endpoint close barriers and registry pins separate semantic teardown from reclamation.
#[derive(Clone, Copy)]
pub struct Panes<'a> {
    input: MuxBorrow<'a>,
}

impl<'a> Panes<'a> {
    /// Borrows live pane data without acquiring guards or pins.
    pub fn new(input: MuxBorrow<'a>) -> Self {
        Self {
            input,
        }
    }

    /// Re-resolves settings immediately after an option commit or pane parent change.
    /// No model borrow may cross this call; it reads inheritance before updating emulator data.
    ///
    /// # Panics
    /// Panics if the pane lacks its screen record or required inherited options.
    pub fn refresh_emulator_settings(&self, pane: PaneKey) {
        let input = self.input;
        let options = OptionViews::new(input.mux(), input.globals());
        let settings = crate::mux::emulator_settings::resolve_pane_settings(options.at(OptionOwner::Pane(pane)));
        input
            .screens()
            .with_pane_mut(pane, |screens| screens.set_settings(settings))
            .expect("settings pane screens are registered");
    }

    /// Takes endpoint ingress and records new output time before the caller starts a parse batch.
    /// Returns the already consumed prefix length; absent process storage yields an empty batch.
    ///
    /// # Panics
    /// Panics if the wall clock precedes the epoch.
    pub fn take_input(&self, pane: PaneKey) -> (Vec<u8>, usize) {
        self.input
            .with_pane_process_mut(pane, |record| {
                let io = record.io_mut();
                let ingress = io
                    .endpoint_mut()
                    .map_or_else(Vec::new, |endpoint| endpoint.take_ingress());
                let consumed = PaneIo::consumed_input(io.base_offset(), *io.output_offset(), ingress.len());
                if consumed != ingress.len() {
                    let elapsed = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap();
                    io.record_output_time(elapsed.as_secs() as i64);
                }
                (ingress, consumed)
            })
            .unwrap_or_default()
    }

    /// Restores moved ingress and advances its output offset after parsing and effect execution.
    /// Rechecks process storage because activity delivery may have retired the pane.
    pub fn restore_input(&self, pane: PaneKey, ingress: Vec<u8>, length: usize) {
        self.input
            .with_pane_process_mut(pane, |record| {
                let io = record.io_mut();
                if let Some(endpoint) = io.endpoint_mut() {
                    endpoint.restore_ingress(ingress);
                }
                let unread = io.unread_len(*io.output_offset());
                io.output_offset_mut()
                    .advance(unread, length);
            });
    }

    /// Commits output generation, window activity and pane flags for a nonempty parse batch.
    /// Returns the public pane identity and whether the caller must deliver its initial activity notice.
    ///
    /// # Panics
    /// Panics if the input pane, process or window is missing.
    pub fn commit_input_activity(&self, pane: PaneKey, mode_active: bool) -> (PaneId, bool) {
        let input = self.input;
        // Step 1: commit generation before window activity, preserving the original cross-store ordering.
        let (window, id) = input.with_registry_and_pane_process_mut(|registry, processes| {
            let pane = registry
                .pane(pane)
                .expect("input pane is registered");
            let record = processes
                .get_mut(pane.model_key())
                .expect("input pane has no process record");
            record
                .io_mut()
                .bump_output_generation();
            (
                pane.window_key()
                    .expect("activity window key"),
                pane.id(),
            )
        });
        super::Windows::new(input).update_activity(window);
        // Step 2: commit all activity flags before the caller can deliver the synchronous notice.
        let notify = input.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(pane)
                .expect("active input pane is registered");
            let notify = !pane
                .flags()
                .contains(PaneFlags::ACTIVITY);
            pane.insert_flags(PaneFlags::ACTIVITY | PaneFlags::CHANGED);
            if mode_active {
                pane.insert_flags(PaneFlags::UNSEENCHANGES);
            }
            notify
        });
        (id, notify)
    }

    /// Port of `spawn_editor_finish()`: process-side take; the caller delivers before dropping the file.
    /// Returns the original flags and wait status, or `None` when no editor remains.
    pub fn finish_editor(&self, pane_key: PaneKey) -> Option<(Box<EditorFile>, PaneFlags, i32)> {
        self.input
            .with_registry_and_pane_process_mut(|registry, processes| {
                let pane = registry
                    .pane_mut(pane_key)
                    .expect("editor pane must be live");
                let process = processes
                    .get_mut(pane_key)?
                    .process_mut();
                let file = process.take_editor()?;
                Some((file, pane.flags(), process.exit_status()))
            })
    }

    /// First half of `window_add_pane()`/`window_pane_create()`: resolves the placement anchor
    /// (`other`, else the active pane), then registers a pinned pane with its parent's cell size,
    /// process and screen records. Requires a live window. The pane is not yet ordered in the
    /// window; the caller expands its scrollbar style from the now-initialized option chain and
    /// passes it to [`Panes::finish_pane`].
    pub fn register_pane(
        &self,
        window: WindowKey,
        other: Option<PaneKey>,
        history_limit: u32,
        flags: SpawnFlags,
    ) -> NewPane {
        let input = self.input;
        let options = OptionViews::new(input.mux(), input.globals());
        let (anchor, size) = input.with_registry(|registry| {
            let window = registry
                .window(window)
                .expect("pane parent disappeared");
            (other.or(window.active_key()), window.size())
        });
        let Size {
            width,
            height,
        } = size;
        let settings =
            crate::mux::emulator_settings::resolve_pane_settings(options.at(OptionOwner::Window(window)));
        let (pane, screens, resize_order, _) = Pane::new(self.input, window, width, height, settings);
        let key = input.with_registry_and_pane_process_and_screens_mut(|registry, processes, records| {
            let key = PaneRecordsMut::new(registry).create_pane(Box::new(pane));
            let mut record = PaneProcessRecord::default();
            record
                .io_mut()
                .set_resize_deadline_order(resize_order);
            // Production panes have no command result until OSC 133 D, unlike empty fixtures.
            record
                .process_mut()
                .set_command_status(None);
            processes
                .register(key, record)
                .expect("pane process record already registered");
            records
                .register(key, screens)
                .expect("pane screens already registered");
            key
        });
        NewPane {
            key,
            window,
            anchor,
            size,
            history_limit,
            flags,
        }
    }

    /// Second half of `window_pane_create()`/`window_add_pane()` for a pane from [`Panes::register_pane`].
    /// Sets the already expanded scrollbar style, then initializes palette, base/history, cursor and
    /// status screens and attempts the hostname title; finally commits index/stacking placement and
    /// invalidates the scene. Option/cursor reads run outside model borrows. Spawns no PTY and assigns
    /// no layout cell.
    pub fn finish_pane(&self, new_pane: NewPane, scrollbar_style: Style, resources: ScreenResources) -> PaneKey {
        let input = self.input;
        let options = OptionViews::new(input.mux(), input.globals());
        let NewPane {
            key,
            window,
            anchor,
            size,
            history_limit,
            flags,
        } = new_pane;
        let Size {
            width,
            height,
        } = size;

        // Step 1: pane presentation and screens, in `window_pane_create()` order.
        let mut palette = ColourPalette::default();
        options
            .at(OptionOwner::Pane(key))
            .with_entry(PANE_COLOURS, |entry| update_palette(&mut palette, entry));
        input.with_registry_and_screens_mut(|registry, screens| {
            let pane = registry
                .pane_mut(key)
                .expect("new pane disappeared");
            pane.set_scrollbar_style(scrollbar_style);
            let pane = screens
                .get_mut(key)
                .expect("new pane screens disappeared");
            *pane.colour_palette_mut() = palette;
            pane.base_mut()
                .init(resources.clone(), width, height, history_limit);
        });
        // The cursor lookup re-enters the registry; no pane borrow crosses it.
        let cursor = super::appearance::default_cursor_value(options, key);
        input
            .screens()
            .with_pane_mut(key, |screens| {
                screens
                    .base_mut()
                    .apply_default_cursor(cursor)
            })
            .expect("cursor pane disappeared");
        let system = rustix::system::uname();
        input
            .screens()
            .with_pane_mut(key, |pane| {
                pane.status_screen_mut()
                    .init(resources, 1, 1, 0);
                pane.base_mut()
                    .set_title(
                        system
                            .nodename()
                            .to_bytes(),
                        false,
                    );
            })
            .expect("new pane screens disappeared");

        // Step 2: window membership, as `window_add_pane()` does after creation.
        input.with_registry_mut(|registry| {
            PaneRecordsMut::new(registry).insert_pane_order(window, key, anchor, flags);
            let window = registry
                .window_mut(window)
                .expect("pane parent disappeared");
            window.bump_redraw_scene_generation();
        });
        key
    }

    /// Snapshots candidate peers in source-window pane order, without pinning them or reading inherited options.
    /// Ports eligibility in `window_pane_copy_key()`/`window_pane_copy_paste()`: excludes the source,
    /// modes, endpointless/input-disabled and zoom-hidden panes. Callers check each peer's synchronize option.
    pub fn synchronized_panes(
        &self,
        source: PaneKey,
        mode_active: impl Fn(PaneKey) -> bool,
    ) -> SmallVec<[PaneKey; 8]> {
        let mut candidates: SmallVec<[PaneKey; 8]> = self
            .input
            .with_registry_and_pane_process(|registry, processes| {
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
                            && processes
                                .get(key)
                                .is_some_and(|record| {
                                    record
                                        .io()
                                        .descriptor()
                                        .is_some()
                                })
                            && !candidate
                                .flags()
                                .contains(PaneFlags::INPUTOFF)
                            && candidate.is_visible(window)
                    })
                    .collect()
            });
        // Mode state is presentation state; query it after the model borrow ends, keeping pane order.
        candidates.retain(|key| !mode_active(*key));
        candidates
    }

    /// Port of `window_pane_copy_paste()`; queues the same application bytes to eligible opted-in peers.
    /// Requires registered source/peer storage; option lookups precede short mutable borrows for writes.
    fn copy_paste(&self, source: PaneKey, bytes: &[u8], mode_active: impl Fn(PaneKey) -> bool) {
        let input = self.input;
        let options = OptionViews::new(input.mux(), input.globals());
        for key in self.synchronized_panes(source, mode_active) {
            if options
                .at(OptionOwner::Pane(key))
                .number(b"synchronize-panes")
                != 0
            {
                log_window_pane_input("window_pane_copy_paste", bytes);
                input.with_pane_process_mut(key, |record| {
                    record
                        .io_mut()
                        .write(bytes)
                });
            }
        }
    }

    /// Pastes application bytes, then fans them out to eligible synchronized peers.
    /// Port of `window_pane_paste()` after its mode gate, which the command input route applies first;
    /// requires pane storage. Ignores absent PTY/input-off panes and paste-marker keys when bracketed
    /// paste is disabled; queues bytes before synchronized fan-out.
    pub fn paste(&self, pane_key: PaneKey, key: Key, bytes: &[u8], mode_active: impl Fn(PaneKey) -> bool) {
        let input = self.input;
        let options = OptionViews::new(input.mux(), input.globals());
        let accepts_paste = input.with_registry_and_pane_process(|registry, processes| {
            let pane = registry
                .pane(pane_key)
                .expect("paste pane disappeared");
            if processes
                .get(pane_key)
                .is_none_or(|record| {
                    record
                        .io()
                        .descriptor()
                        .is_none()
                })
                || pane
                    .flags()
                    .contains(PaneFlags::INPUTOFF)
            {
                return false;
            }
            // With no mode installed, the selected screen is the pane-owned base screen.
            !(key.is_paste()
                && !input
                    .screens()
                    .with_pane(pane_key, |screens| {
                        screens
                            .base()
                            .mode()
                            .contains(ScreenMode::BRACKET_PASTE)
                    })
                    .unwrap_or(false))
        });
        if !accepts_paste {
            return;
        }
        log_window_pane_input("window_pane_paste", bytes);
        input.with_pane_process_mut(pane_key, |record| {
            record
                .io_mut()
                .write(bytes)
        });
        if options
            .at(OptionOwner::Pane(pane_key))
            .number(b"synchronize-panes")
            != 0
        {
            self.copy_paste(pane_key, bytes, mode_active);
        }
    }

    /// Queries the endpoint/INPUTOFF gates for application input, without selecting a mode or encoding a key.
    /// The controller checks mode priority before this step; the pane must still be registered.
    pub fn accepts_application_input(&self, pane_key: PaneKey) -> bool {
        self.input
            .with_registry_and_pane_process(|registry, processes| {
                let pane = registry
                    .pane(pane_key)
                    .expect("key routing pane disappeared");
                processes
                    .get(pane_key)
                    .is_some_and(|record| {
                        record
                            .io()
                            .descriptor()
                            .is_some()
                    })
                    && !pane
                        .flags()
                        .contains(PaneFlags::INPUTOFF)
            })
    }

    /// Parent lookup and EXITED gate from `window_pane_update_focus()`.
    pub fn focus_window(&self, key: PaneKey) -> Option<WindowKey> {
        self.input
            .with_registry(|registry| {
                let pane = registry.pane(key)?;
                if pane
                    .flags()
                    .contains(PaneFlags::EXITED)
                {
                    return None;
                }
                Some(
                    pane.window_key()
                        .expect("pane has no window"),
                )
            })
    }

    /// Queues the requested focus report without dispatching pane or mode callbacks.
    pub fn queue_focus_report(&self, key: PaneKey, focused: bool) {
        self.input
            .with_registry_and_pane_process_and_screens_mut(|_, processes, screens| {
                if screens
                    .get(key)
                    .is_some_and(|screens| {
                        screens
                            .base()
                            .mode()
                            .contains(ScreenMode::FOCUS_EVENTS)
                    })
                {
                    // This only queues endpoint bytes; no pane or mode callback is dispatched.
                    if let Some(record) = processes.get_mut(key) {
                        record
                            .io_mut()
                            .write(if focused { b"\x1B[I" } else { b"\x1B[O" });
                    }
                }
            });
    }

    /// Commits the focus flag after notice delivery, if pane storage remains.
    pub fn commit_focus(&self, key: PaneKey, focused: bool) {
        self.input
            .with_registry_mut(|registry| {
                if let Some(pane) = registry.pane_mut(key) {
                    pane.set_flags(PaneFlags::FOCUSED, focused);
                }
            });
    }

    /// Writes an already resolved theme report after presentation commits the changed theme.
    /// Clears the pending screen flag before queueing light/dark bytes; unknown only clears the flag.
    pub fn send_theme_update(&self, key: PaneKey, theme: ClientTheme) {
        let input = self.input;
        input.with_registry_and_pane_process_mut(|registry, processes| {
            let pane = registry
                .pane_mut(key)
                .expect("theme pane disappeared");
            let mut empty = PaneIo::default();
            let io = processes
                .get_mut(key)
                .map_or(&mut empty, |record| record.io_mut());
            input
                .screens()
                .remove_flags(key, crate::emulator::pane_screens::ScreenFlags::THEMECHANGED);
            pane.send_theme_update(io, theme);
        });
    }

    /// Applies only this pane's scrollbar expiry, clearing hover before hiding it.
    /// Port of `window_pane_scrollbar_timer()`; unrelated owner/kind events are ignored and removed keys are safe.
    pub fn handle_scrollbar_due(&self, key: PaneKey, due: DueDeadline, fx: &mut MuxEffects) {
        if due.owner != DeadlineOwner::Pane(key) || due.kind != DeadlineKind::PaneScrollbar {
            return;
        }
        self.set_scrollbar_hover(key, false);
        self.hide_scrollbar(key, fx);
    }

    /// Marks a visible scrollbar for redraw, including its overlay footprint.
    /// Port of `window_pane_scrollbar_redraw()`; requires registered pane/parent storage; hidden scrollbars do nothing.
    pub fn redraw_scrollbar(&self, key: PaneKey) {
        let input = self.input;
        let (visible, overlay) = input.with_registry(|registry| {
            let pane = registry
                .pane(key)
                .expect("scrollbar pane disappeared");
            let window_key = pane
                .window_key()
                .expect("pane has no window");
            let window = registry
                .window_storage(window_key)
                .expect("pane window disappeared");
            let modes = pane.scrollbar_modes(registry, window);
            let alternate = input
                .screens()
                .is_alternate(key);
            (
                pane.scrollbar_visible(
                    window,
                    modes,
                    pane.scrollbar_facts()
                        .visible,
                    alternate,
                ),
                pane.scrollbar_overlay(window, modes, alternate),
            )
        });
        if !visible {
            return;
        }
        if overlay {
            input
                .screens()
                .insert_flags(key, crate::emulator::pane_screens::ScreenFlags::REDRAW);
        } else {
            input
                .screens()
                .insert_flags(key, crate::emulator::pane_screens::ScreenFlags::REDRAWSCROLLBAR);
        }
    }

    /// Port of `window_pane_scrollbar_redraw_visibility()`; marks pane redraw and invalidates the parent's scene.
    /// Requires registered related owners; requests window redraw after the state borrow ends.
    fn redraw_scrollbar_visibility(&self, key: PaneKey, fx: &mut MuxEffects) {
        let input = self.input;
        // Step 1: mark the pane and invalidate its parent's scene before requesting client redraw.
        let window_key = input.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(key)
                .expect("scrollbar pane disappeared");
            input
                .screens()
                .insert_flags(key, crate::emulator::pane_screens::ScreenFlags::REDRAW);
            let window_key = pane
                .window_key()
                .expect("pane has no window");
            let window = registry
                .window_mut(window_key)
                .expect("pane window disappeared");
            window.bump_redraw_scene_generation();
            window_key
        });
        // Step 2: preserve server_redraw_window's exact client flag mask.
        fx.push(MuxEffect::Invalidate(Invalidation::Window {
            window: window_key,
            flags: ClientFlags::ALL_REDRAW,
        }));
    }

    /// Arms the inherited timeout only for a currently visible auto-hidden scrollbar.
    /// Port of `window_pane_scrollbar_start_timer()`; absent panes or ineligible policies do nothing.
    /// Reads milliseconds from parent options outside the registry, replacing the existing deadline.
    pub fn start_scrollbar_timer(&self, key: PaneKey) {
        let input = self.input;
        let options = OptionViews::new(input.mux(), input.globals());
        let timer = input.with_registry(|registry| {
            let pane = registry.pane(key)?;
            let window_key = pane
                .window_key()
                .expect("pane has no window");
            let window = registry
                .window_storage(window_key)
                .expect("pane window disappeared");
            if !window.scrollbar_auto_hides()
                || !pane
                    .scrollbar_facts()
                    .visible
            {
                return None;
            }
            Some((OptionOwner::Window(window_key), pane.scrollbar_deadline_order()))
        });
        let Some((window_owner, deadline_order)) = timer else {
            return;
        };
        let deadline_order = deadline_order.expect("registered pane has no scrollbar deadline order");
        let delay_milliseconds = options
            .at(window_owner)
            .number(b"pane-scrollbars-timeout") as u32;
        let deadline =
            tokio::time::Instant::now() + std::time::Duration::from_millis(u64::from(delay_milliseconds));
        input
            .deadlines()
            .arm(DeadlineOwner::Pane(key), DeadlineKind::PaneScrollbar, deadline_order, deadline);
    }

    /// Shows an eligible auto-hidden scrollbar and optionally restarts its timeout.
    /// Port of `window_pane_scrollbar_show()`; requires pane/parent storage. Cancels the old timeout
    /// even if already visible; visibility changes invalidate the scene and request window redraw.
    pub fn show_scrollbar(&self, key: PaneKey, start_timer: bool, fx: &mut MuxEffects) {
        let eligible = self
            .input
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
                window.scrollbar_auto_hides()
                    && pane.shows_scrollbar(
                        window,
                        pane.scrollbar_modes(registry, window),
                        self.input
                            .screens()
                            .is_alternate(key),
                    )
            });
        if !eligible {
            return;
        }
        let changed = self.set_scrollbar_visible(key, true);
        self.input
            .deadlines()
            .disarm(DeadlineOwner::Pane(key), DeadlineKind::PaneScrollbar);
        if start_timer {
            self.start_scrollbar_timer(key);
        }
        if changed {
            self.redraw_scrollbar_visibility(key, fx);
        }
    }

    /// Cancels the timeout and redraws only when a registered pane actually became hidden.
    /// Port of `window_pane_scrollbar_hide()`; removed panes are ignored, and hiding clears hover state.
    pub fn hide_scrollbar(&self, key: PaneKey, fx: &mut MuxEffects) {
        self.input
            .deadlines()
            .disarm(DeadlineOwner::Pane(key), DeadlineKind::PaneScrollbar);
        let changed = self.set_scrollbar_visible(key, false);
        if !changed {
            return;
        }
        self.redraw_scrollbar_visibility(key, fx);
    }

    /// Commits the auto-hide latch without redraw or deadline effects; stale pane keys do nothing.
    pub(crate) fn set_scrollbar_visible(&self, key: PaneKey, visible: bool) -> bool {
        self.input
            .with_registry_mut(|registry| {
                registry
                    .pane_mut(key)
                    .is_some_and(|pane| pane.set_scrollbar_visible(visible))
            })
    }

    /// Records mouse hover without changing visibility or timers; stale pane keys do nothing.
    pub fn set_scrollbar_hover(&self, key: PaneKey, hovered: bool) {
        self.input
            .with_registry_mut(|registry| {
                if let Some(pane) = registry.pane_mut(key) {
                    pane.set_scrollbar_hover(hovered);
                }
            });
    }

    /// Releases retained pane storage, deferring reclamation until the last pin is gone.
    /// Port of `window_pane_remove_ref()`; requires a registered pane and matching pin.
    /// Zero pins enqueue deferred free rather than reclaiming inside the registry borrow; `source` is diagnostic only.
    pub(crate) fn release_pane(&self, key: PaneKey, source: &[u8]) {
        let input = self.input;
        let (id, references) = {
            let mut registry = input
                .mux()
                .registry()
                .borrow_mut();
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
        };
        crate::log_debug!("window_pane_remove_ref: %{} {}, now {}", id.get(), LogBytes::new(source), references);
        if references == 0 {
            input.defer_free(DeferredFree::Pane(key));
        }
    }

    /// Detaches identity and marks destruction before parent-facing cleanup in `window_pane_destroy()`.
    /// Storage and the initial pane pin remain until the close barrier completes.
    pub fn detach_destroyed_pane(&self, key: PaneKey) {
        self.input
            .with_registry_mut(|registry| {
                registry.detach_pane_index(key);
                registry
                    .pane_mut(key)
                    .expect("destroyed pane disappeared")
                    .insert_flags(PaneFlags::DESTROYED);
            });
    }

    /// Releases the initial pane pin only after destroyed-pane endpoint closure and queued-request cancellation.
    pub fn finish_pane_destroy(&self, key: PaneKey) {
        self.release_pane(key, b"window_pane_destroy");
    }

    /// Port of `window_pane_wait_finish()`: detaches the wait item and computes its shell-compatible status.
    /// Missing status yields 128 plus SIGHUP; command/client completion belongs to the caller.
    pub fn take_wait_completion(&self, key: PaneKey) -> Option<(QueueItemId, i32)> {
        self.input
            .with_registry_and_pane_process_mut(|registry, processes| {
                let pane = registry
                    .pane_mut(key)
                    .expect("waiting pane disappeared");
                let process = processes
                    .get_mut(key)?
                    .process_mut();
                let item_id = process.take_wait_item()?;
                let signal = process.exit_status() & 0x7f;
                let killed = 128 + Signal::SIGHUP as i32;
                let retval = if !pane
                    .flags()
                    .contains(PaneFlags::STATUSREADY)
                {
                    killed
                } else if signal == 0 {
                    (process.exit_status() & 0xff00) >> 8
                } else if signal < 127 {
                    signal + 128
                } else {
                    killed
                };
                Some((item_id, retval))
            })
    }

    /// Port of `window_pane_free()`: take step, requiring completed semantic cleanup/closure.
    /// Nonzero pins defer removal. At zero, returns owners for explicit cross-store release by the caller.
    ///
    /// # Panics
    /// Panics if pane storage is missing or cannot be removed at zero pins.
    pub fn take_reclaimable_pane(&self, key: PaneKey) -> Option<ReclaimedPane> {
        let input = self.input;
        // Step 1: pinned storage remains untouched, including every companion.
        let (pane_id, references) = input.with_registry(|registry| {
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
            return None;
        }
        // Step 2: detach model, process and screens in one ordered borrow.
        let Some((owner, process, screens)) =
            input.with_registry_and_pane_process_and_screens_mut(|registry, processes, screens| {
                let owner = registry.remove_pane(key)?;
                Some((owner, processes.take(key), screens.take(key)))
            })
        else {
            crate::fatalx!("failed to remove pane root");
        };
        Some(ReclaimedPane {
            owner,
            process,
            screens,
        })
    }

    /// Transfers an owned action into the registered pane's FIFO or its parent's pending window FIFO.
    /// Returns `Pending` without closing resources or executing callbacks in this call.
    pub fn enqueue_pane_lifecycle(
        input: MuxBorrow<'_>,
        key: PaneKey,
        action: PaneCloseAction,
    ) -> PaneLifecycleResult {
        input.with_registry_and_pane_process_mut(|registry, processes| {
            let empty = PaneIo::default();
            let io = processes
                .get(key)
                .map_or(&empty, |record| record.io());
            PaneRecordsMut::new(registry).enqueue_pane_lifecycle(key, io, action)
        })
    }

    /// Opens the PTY then pipe endpoint only when neither pane nor parent has pending lifecycle work.
    /// Detached pane storage remains eligible; destroyed or missing panes never open endpoints.
    pub fn open_lifecycle_endpoints(
        &self,
        key: PaneKey,
        resources: &mut IoResources,
        ready: &Arc<EndpointReadyQueue>,
    ) {
        self.input
            .with_registry_and_pane_process_mut(|registry, processes| {
                let Some(pane) = registry.pane(key) else { return };
                let window_ready = match pane.window_key() {
                    Some(window) => {
                        let window = registry
                            .window_storage(window)
                            .expect("pane parent disappeared");
                        window
                            .pending_lifecycle()
                            .is_none()
                    }
                    None => true,
                };
                let should_open = !pane
                    .flags()
                    .contains(PaneFlags::DESTROYED)
                    && pane
                        .pending_lifecycle()
                        .is_none()
                    && window_ready;
                if !should_open {
                    return;
                }
                let Some(record) = processes.get_mut(key) else { return };
                let io_state = record.io_mut();
                if let Some(endpoint) = io_state.endpoint_mut() {
                    endpoint.open(resources, ready);
                }
                if let Some(endpoint) = io_state.pipe_endpoint_mut() {
                    endpoint.open(resources, ready);
                }
            });
    }

    /// Tests pane exit readiness using current process state, including panes without a process record.
    /// Missing pane storage is not ready; buffered output and waiting commands keep the pane alive.
    pub fn is_destroy_ready(&self, key: PaneKey) -> bool {
        self.input
            .with_registry_and_pane_process(|registry, processes| {
                let record = processes.get(key);
                let empty = PaneIo::default();
                let io = record.map_or(&empty, |record| record.io());
                let process = record.map(|record| record.process());
                let wait_item = process.and_then(|process| process.wait_item());
                let editor_pending = process.is_some_and(|process| process.editor_pending());
                registry
                    .pane(key)
                    .is_some_and(|pane| pane.is_destroy_ready(io, wait_item, editor_pending))
            })
    }

    /// Advances a surviving pane's FIFO after an action, or reports that destroyed state needs finalization.
    /// Rechecks storage and destruction because the action may have reentered model teardown.
    pub fn advance_completed_lifecycle(&self, key: PaneKey, destroyed: bool, check_destroyed: bool) -> bool {
        self.input
            .with_registry_and_pane_process_mut(|registry, processes| {
                let pane = registry.pane_mut(key)?;
                let destroyed = destroyed
                    || (check_destroyed
                        && pane
                            .flags()
                            .contains(PaneFlags::DESTROYED));
                if !destroyed {
                    let empty = PaneIo::default();
                    let io = processes
                        .get(key)
                        .map_or(&empty, |record| record.io());
                    pane.advance_lifecycle(io);
                }
                Some(destroyed)
            })
            == Some(true)
    }

    /// Queues a respawn behind the pane's endpoint close barrier.
    /// Requires a registered pane and prepared owned request with deferred completion; parent barriers take priority.
    pub fn request_respawn(&self, key: PaneKey, request: OwnedRespawnRequest) -> PaneLifecycleResult {
        Self::enqueue_pane_lifecycle(self.input, key, PaneCloseAction::Respawn(request))
    }

    /// Requests pipe closure unless an existing lifecycle already owns the close barrier.
    /// Requires pane storage; returns `Pending` in both cases, with no PTY closure for a new pipe-only action.
    pub fn request_pipe_close(&self, key: PaneKey) -> PaneLifecycleResult {
        self.input
            .with_registry_and_pane_process_mut(|registry, processes| {
                let pane = registry
                    .pane_mut(key)
                    .expect("pipe pane disappeared");
                let empty = PaneIo::default();
                let io = processes
                    .get(key)
                    .map_or(&empty, |record| record.io());
                match pane.pending_lifecycle() {
                    Some(_) => PaneLifecycleResult::Pending,
                    None => pane.enqueue_lifecycle(io, PaneCloseAction::PipeClose),
                }
            })
    }

    /// Queues a pipe command behind the pane's endpoint close barrier.
    /// Requires pane storage and an owned request; the pipe-only action preserves the pane PTY.
    pub fn request_pipe_command(&self, key: PaneKey, request: PipeCommandRequest) -> PaneLifecycleResult {
        Self::enqueue_pane_lifecycle(self.input, key, PaneCloseAction::PipeCommand(request))
    }

    /// Whether the pane or its parent already requires an endpoint close barrier.
    /// Requires registered pane/parent storage; performs only a snapshot query, not close admission.
    pub fn respawn_needs_close(&self, key: PaneKey) -> bool {
        self.input
            .with_registry_and_pane_process(|registry, processes| {
                PaneRecords::new(registry).pane_respawn_needs_close(key, processes)
            })
    }

    /// Detaches retired endpoint fields from the required pane, then drops them outside the registry borrow.
    /// Must follow successful barrier completion; slot selection preserves endpoints not included in the set.
    pub fn finish_pane_close_set(input: MuxBorrow<'_>, close: PaneCloseSet) {
        let endpoints = input.with_registry_and_pane_process_mut(|registry, processes| {
            let pane = registry
                .pane(close.pane())
                .expect("closing pane disappeared");
            let mut empty = PaneIo::default();
            let io = processes
                .get_mut(close.pane())
                .map_or(&mut empty, |record| record.io_mut());
            close.take_closed_endpoints(pane, io)
        });
        drop(endpoints);
    }

    /// Takes and drives a pane's active close barrier, retaining its remaining action FIFO on the owner.
    /// Returns `None` for absent pane/lifecycle or a close error; reports errors once and restores the barrier.
    /// Success transfers the continuation and close set for endpoint release/effects outside registry borrows.
    pub fn step_pane_lifecycle(
        &self,
        key: PaneKey,
        resources: &mut IoResources,
    ) -> Option<PaneLifecycleCompletion> {
        let mut close = self
            .input
            .with_registry_mut(|registry| {
                let pane = registry.pane_mut(key)?;
                let pending = pane.pending_lifecycle_mut()?;
                let close = pending.take_close();
                assert_eq!(key, close.pane(), "pane lifecycle key mismatch");
                Some(close)
            })?;
        let step = close.step(
            self.input
                .mux(),
            self.input
                .process(),
            resources,
        );
        let outcome = match step {
            Ok(()) => (true, true),
            Err(error) => {
                close.report_failure(&error);
                self.restore_pane_close_set(key, close);
                return None;
            }
        };
        let action = self
            .input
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

    /// Returns an unsuccessful barrier to its existing pane lifecycle without replacing the queued actions.
    /// The pane and lifecycle must still be retained until closure can be retried.
    fn restore_pane_close_set(&self, key: PaneKey, close: PaneCloseSet) {
        self.input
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

    /// Detaches a destroyed pane's lifecycle and hands back its later actions in FIFO order.
    /// Requires retained pane/lifecycle state; the caller cancels respawn/pipe requests outside
    /// registry borrows, then releases the initial pin with `finish_pane_destroy`.
    pub fn take_destroyed_pane_lifecycle(&self, key: PaneKey) -> VecDeque<PaneCloseAction> {
        let mut pending = self
            .input
            .with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(key)
                    .expect("destroyed pane disappeared");
                pane.take_pending_lifecycle()
                    .expect("destroyed pane lifecycle must remain owner-visible")
            });
        pending.take_queued()
    }

    /// Port of `window_pane_get_pane_lines()`; floats use pane options, tiled panes use parent window options.
    /// Requires registered pane/parent storage; reads model options and concrete global window defaults.
    pub fn pane_border_lines(&self, key: PaneKey) -> PaneBorderLines {
        let input = self.input;
        super::appearance::pane_border_lines(input.mux(), input.globals(), key)
    }

    /// Port of `window_pane_get_pane_status()`; resolves the effective border-status row without held model borrows.
    /// Requires pane/parent storage. Zoom modes may suppress status; tiled panes use window policy,
    /// while borderless floats suppress it and other floats resolve pane-local/floating-only choices.
    pub fn pane_status(&self, key: PaneKey, mode: PaneModeFacts) -> PaneStatus {
        let input = self.input;
        PaneStatus::for_pane(input.mux(), OptionViews::new(input.mux(), input.globals()), key, mode)
    }
}

/// Logs the C-string-visible prefix of binary input only when logging is enabled.
/// Matches the `%.*s` logging in `window_pane_paste()`/`window_pane_copy_paste()`; transmitted bytes are untouched.
fn log_window_pane_input(operation: &str, bytes: &[u8]) {
    if !log_enabled() {
        return;
    }
    let visible_length = bytes
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(bytes.len());
    crate::log_debug!("{}: {}", operation, LogBytes::new(&bytes[..visible_length]));
}

/// Queues server destruction of a registered pane after endpoint closure, retaining notification intent.
/// Defers the destruction portion of `window_pane_error_callback()`; always returns `Pending`.
pub fn window_pane_request_server_destroy(
    input: MuxBorrow<'_>,
    key: PaneKey,
    notify: bool,
) -> PaneLifecycleResult {
    Panes::enqueue_pane_lifecycle(
        input,
        key,
        PaneCloseAction::ServerDestroy {
            notify,
        },
    )
}

/// Data step of `window_pane_resize()`: everything before the mode resize and the `pane-resized` notice.
/// Returns `None` without effects when the size is unchanged; otherwise stops synchronized output,
/// queues the PTY transition, resizes the base screen (reflowing unless a saved grid exists) and
/// returns the committed old/new dimensions for the caller's mode resize and notice.
/// # Panics
/// The pane must be registered with a window, process record and screens.
pub fn commit_pane_resize(
    input: MuxBorrow<'_>,
    writer: WriterBorrow<'_>,
    key: PaneKey,
    size: Size,
) -> Option<PaneResizeFacts> {
    let Size {
        width,
        height,
    } = size;
    let changed = input.with_registry(|registry| {
        let pane = registry
            .pane(key)
            .expect("resized pane disappeared");
        pane.size() != size
    });
    if !changed {
        return None;
    }
    screen_write_stop_sync(writer, key);
    let resize = input.with_registry_and_pane_process_and_screens_mut(|registry, processes, screens| {
        let pane = registry
            .pane_mut(key)
            .expect("resized pane disappeared");
        let io = processes
            .get_mut(key)
            .expect("resized pane has no process record")
            .io_mut();
        let resize = pane.queue_resize(io, width, height);
        crate::log_debug!(
            "window_pane_resize: %{} resize {}x{}",
            pane.id()
                .get(),
            width,
            height
        );
        let pane = screens
            .get_mut(key)
            .expect("resized pane screens disappeared");
        let reflow = pane
            .base()
            .saved_grid()
            .is_none();
        pane.base_mut()
            .resize(width, height, reflow);
        resize
    });
    let window = input.with_registry(|registry| {
        registry
            .pane(key)
            .expect("resized pane disappeared")
            .window_key()
            .expect("resized pane has no window")
    });
    let (old_width, old_height) = resize.old_size();
    Some(PaneResizeFacts {
        pane: key,
        window,
        size,
        old_size: Size {
            width: old_width,
            height: old_height,
        },
    })
}

#[cfg(test)]
mod tests {
    mod io {
        use super::super::{DeadlineKind, DeadlineOwner, ScreenMode};
        use crate::kernel::PaneBufferOffset;
        use crate::kernel::pane_id::PaneId;
        use crate::server::layout_fix::resize_pane;

        use crate::process::PaneIo;
        use crate::runtime::{ModelLink, NativeEndpoint, begin_close_set};

        /// An unchanged size must not end sync output or touch either pending resize state or deadlines.
        #[test]
        fn unchanged_size_keeps_synchronized_output_active() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = crate::emulator::test_support::input::PaneFixture::new(0);
            let core = fixture.core();
            let mux = core.mux_borrow();
            let key = fixture.pane();
            fixture.parse(b"\x1b[?2026h");
            let size = mux.with_registry(|registry| {
                registry
                    .pane(key)
                    .unwrap()
                    .size()
            });
            assert!(
                mux.deadlines()
                    .is_armed(DeadlineOwner::Pane(key), DeadlineKind::PaneSynchronizedOutput)
            );
            resize_pane(core.server_borrow(), key, size);
            mux.with_registry_and_screens(|_, screens| {
                assert!(
                    screens
                        .get(key)
                        .unwrap()
                        .base()
                        .mode()
                        .contains(ScreenMode::SYNC)
                );
            });
            assert!(
                mux.deadlines()
                    .is_armed(DeadlineOwner::Pane(key), DeadlineKind::PaneSynchronizedOutput)
            );
            assert_eq!(
                mux.with_pane_process(key, |record| record
                    .io()
                    .has_pending_resizes()),
                Some(false)
            );
        }

        mod pipe_output {
            use super::{ModelLink, NativeEndpoint, PaneId, PaneIo, begin_close_set};
            use crate::runtime::test_support::receive_input;
            use std::os::unix::net::UnixStream;

            /// Given partially consumed binary output, forwarding preserves PTY ingress and queues only new bytes.
            #[test]
            fn forwarding_keeps_ingress_and_advances_the_pipe_offset_once() {
                crate::app::driver::run_role(|| async {
                    // Given
                    let mut driver =
                        crate::app::driver::RoleDriver::start(crate::app::core::test_support::test_core())
                            .expect("test driver");
                    let mut pane = PaneIo::default();
                    let (pty, mut pty_peer) = UnixStream::pair().expect("PTY socket");
                    let (pipe, _pipe_peer) = UnixStream::pair().expect("pipe socket");
                    pane.install_endpoint(NativeEndpoint::create(
                        pty.into(),
                        ModelLink::Pane(PaneId::new(0)),
                        true,
                        true,
                    ));
                    let output = b"old\0\xffnew";
                    pane.set_base_offset(7);
                    receive_input(
                        &mut driver,
                        |edit| {
                            edit(
                                pane.endpoint_mut()
                                    .expect("PTY endpoint"),
                            )
                        },
                        &mut pty_peer,
                        &output[..3],
                    )
                    .await;
                    pane.output_offset_mut()
                        .advance(10, 10);
                    pane.start_pipe(NativeEndpoint::create(
                        pipe.into(),
                        ModelLink::Pane(PaneId::new(0)),
                        true,
                        true,
                    ));
                    receive_input(
                        &mut driver,
                        |edit| {
                            edit(
                                pane.endpoint_mut()
                                    .expect("PTY endpoint"),
                            )
                        },
                        &mut pty_peer,
                        &output[3..],
                    )
                    .await;

                    // When
                    pane.forward_output_to_pipe(0);

                    // Then
                    assert_eq!(
                        pane.endpoint()
                            .expect("PTY endpoint")
                            .ingress(),
                        output
                    );
                    assert_eq!(pane.pipe_queue(), output.len() - 3);
                    assert_eq!(
                        pane.pipe_offset()
                            .used(),
                        pane.base_offset() + output.len()
                    );
                    pane.forward_output_to_pipe(0);
                    assert_eq!(
                        pane.pipe_queue(),
                        output.len() - 3,
                        "already forwarded bytes must not be queued again"
                    );
                    assert_eq!(
                        pane.endpoint()
                            .expect("PTY endpoint")
                            .ingress(),
                        output
                    );
                    begin_close_set(
                        driver
                            .io_context()
                            .io()
                            .resources_mut(),
                        &mut [pane
                            .endpoint_mut()
                            .expect("PTY endpoint")],
                    )
                    .expect("PTY endpoint close");
                    driver
                        .shutdown()
                        .await
                        .expect("test shutdown");
                })
                .expect("test runtime");
            }
        }

        #[test]
        fn new_data_consumption_stays_clamped_to_the_input_length() {
            let offset = PaneBufferOffset::new(14);
            assert_eq!(PaneIo::consumed_input(10, offset, 3), 3);
        }

        #[test]
        fn advancing_an_offset_clamps_the_size_and_preserves_wrapping() {
            let mut offset = PaneBufferOffset::new(usize::MAX - 1);
            offset.advance(3, usize::MAX);
            assert_eq!(offset.used(), 1);
        }
    }

    use super::*;
    use crate::app::core::CoreState;
    use crate::emulator::screen::Screen;
    use crate::events::Events;
    use crate::kernel::pane_id::PaneId;
    use crate::mux::window::PaneClientFacts;
    use crate::mux::window::{ScrollbarMode, ScrollbarPosition, WindowRegistryMut, test_support};
    use crate::runtime::{ModelLink, NativeEndpoint};
    use crate::ui::prompt::Prompt;
    use bstr::BString;
    use std::rc::Rc;
    use std::sync::Arc;

    #[test]
    fn waiting_commands_use_sighup_without_a_final_status_and_keep_recorded_exit_codes() {
        crate::app::driver::run_role(|| async {
            let owner = crate::app::core::test_support::test_core();
            let core = owner.shared_state();
            let clients = core.client_borrow();
            let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
            for (status, expected) in [
                (None, 128 + Signal::SIGHUP as i32),
                (Some(0), 0),
                (Some(7 << 8), 7),
                (Some(Signal::SIGTERM as i32), 128 + Signal::SIGTERM as i32),
                (Some(0x7f | (Signal::SIGSTOP as i32) << 8), 128 + Signal::SIGHUP as i32),
            ] {
                let key = test_support::pane(
                    &core,
                    Size {
                        width: 80,
                        height: 24,
                    },
                );
                let client = crate::client::test_support::register_test_client(&core, b"waiting");
                let wait = clients
                    .admission()
                    .append(Some(client), crate::command::test_support::waiting_command(&core));
                assert_eq!(
                    crate::command::queue::cmdq_next(
                        core.command_borrow(),
                        Some(client),
                        &mut driver.io_context()
                    ),
                    0
                );
                let continued = Rc::new(crate::queue::QueueState::default());
                clients
                    .admission()
                    .append(
                        Some(client),
                        crate::command::test_support::recording_command(
                            &core,
                            Rc::clone(&continued),
                            b"continued",
                        ),
                    );
                core.mux_borrow()
                    .with_registry_and_pane_process_mut(|registry, processes| {
                        let process = processes
                            .get_mut(key)
                            .unwrap()
                            .process_mut();
                        process.set_wait_item(Some(wait));
                        if let Some(status) = status {
                            registry
                                .pane_mut(key)
                                .unwrap()
                                .record_exit_status(process, status);
                        }
                    });

                crate::server::pane_wait::finish_wait(core.server_borrow(), key);

                assert_eq!(
                    clients.with_clients(|clients| clients
                        .client(client)
                        .unwrap()
                        .exit_status()),
                    expected
                );
                assert_eq!(
                    clients
                        .queue()
                        .running(crate::queue::QueueOwner::Client(client)),
                    Some(wait)
                );
                assert_eq!(
                    core.mux_borrow()
                        .with_pane_process(key, |record| record
                            .process()
                            .wait_item()),
                    Some(None)
                );
                assert_eq!(
                    crate::command::queue::cmdq_next(
                        core.command_borrow(),
                        Some(client),
                        &mut driver.io_context()
                    ),
                    1
                );
                assert_eq!(crate::command::test_support::recorded_runs(&continued, b"continued"), 1);
                assert_eq!(
                    clients
                        .queue()
                        .running(crate::queue::QueueOwner::Client(client)),
                    None
                );
            }
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    /// A retained waiting item that is no longer current must not receive a result or be continued.
    #[test]
    fn waiting_commands_do_not_continue_a_non_current_item() {
        crate::app::driver::run_role(|| async {
            let owner = crate::app::core::test_support::test_core();
            let core = owner.shared_state();
            let clients = core.client_borrow();
            let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
            let key = test_support::pane(
                &core,
                Size {
                    width: 80,
                    height: 24,
                },
            );
            let client = crate::client::test_support::register_test_client(&core, b"non-current");
            let wait = clients
                .admission()
                .append(Some(client), crate::command::test_support::waiting_command(&core));
            assert_eq!(
                crate::command::queue::cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()),
                0
            );
            clients
                .queue()
                .with_queue(crate::queue::QueueOwner::Client(client), |queue| {
                    queue.remove(wait);
                    assert_eq!(queue.start_next(), None);
                    queue.append(wait);
                });
            core.mux_borrow()
                .with_pane_process_mut(key, |record| {
                    record
                        .process_mut()
                        .set_wait_item(Some(wait))
                });

            crate::server::pane_wait::finish_wait(core.server_borrow(), key);

            assert!(
                clients
                    .queue()
                    .with_item(wait, |item| item.is_waiting())
            );
            assert_eq!(
                clients.with_clients(|clients| clients
                    .client(client)
                    .unwrap()
                    .exit_status()),
                0
            );
            assert_eq!(
                core.mux_borrow()
                    .with_pane_process(key, |record| record
                        .process()
                        .wait_item()),
                Some(None)
            );
            clients
                .queue()
                .continue_item(wait);
            assert_eq!(
                crate::command::queue::cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()),
                0
            );
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    mod teardown_order {
        use super::*;
        use crate::app::core::test_support::test_core;
        use crate::app::driver::{RoleDriver, run_role};
        use crate::command::queue::cmdq_next;
        use crate::emulator::input::{InputOwner, InputParserHandle};
        use crate::events::probe;
        use crate::runtime::EndpointEvent;
        use crate::runtime::InputDeadlineOwner;
        use crate::runtime::JobTerminalCause;
        use crate::server::window_pane_endpoint_event;
        use crate::ui::mode::ModeCtx;
        use crate::ui::mode::WindowModeEntry;
        use crate::ui::mode::descriptor::probe::ModeFixture;
        use crate::ui::mode::panes::WindowPanesFlags;
        use crate::ui::mode::state::{ModeState, ModeStateScreen};
        use crate::ui::pane::prompt::PanePrompt;
        use crate::ui::prompt::options::PromptOptions;
        use crate::ui::prompt::{
            PromptContinuation, PromptKind, PromptResult, continuation::probe::PromptProbe,
        };
        use std::cell::RefCell;
        use std::io::{ErrorKind, Read};
        use std::os::unix::net::UnixStream;
        use std::time::Duration;

        type Trace = Rc<RefCell<Vec<&'static str>>>;

        /// Installs independent, witnessed descriptors without introducing transport tasks.
        fn install_endpoints(core: &CoreState, key: PaneKey) -> [UnixStream; 2] {
            let (pty, pty_peer) = UnixStream::pair().unwrap();
            let (pipe, pipe_peer) = UnixStream::pair().unwrap();
            for peer in [&pty_peer, &pipe_peer] {
                peer.set_nonblocking(true)
                    .unwrap();
            }
            core.mux_borrow()
                .with_registry_and_pane_process_mut(|registry, processes| {
                    let pane = registry
                        .pane_mut(key)
                        .unwrap();
                    let io = processes
                        .get_mut(key)
                        .unwrap()
                        .io_mut();
                    io.install_endpoint(NativeEndpoint::create(
                        pty.into(),
                        ModelLink::Pane(pane.id()),
                        true,
                        true,
                    ));
                    io.start_pipe(NativeEndpoint::create(pipe.into(), ModelLink::Pane(pane.id()), true, true));
                });
            [pty_peer, pipe_peer]
        }

        fn install_prompt(core: &CoreState, key: PaneKey, on_free: impl FnOnce() + 'static) {
            let callbacks = PromptContinuation::Probe(PromptProbe::new(
                Box::new(|_, _, _, _| PromptResult::PROMPT_CONTINUE),
                Some(Box::new(on_free)),
            ));
            install_prompt_callbacks(core, key, callbacks);
        }

        fn install_prompt_callbacks(core: &CoreState, key: PaneKey, callbacks: PromptContinuation) {
            let prompt = Prompt::new(
                core.ui_borrow()
                    .prompt(),
                PromptOptions {
                    continuation: Some(callbacks),
                    ..Default::default()
                },
            );
            core.ui_borrow()
                .with_pane_ui_mut(key, |ui| {
                    ui.install_prompt(prompt, Rc::new(PanePrompt::new(None, PromptKind::PROMPT_TYPE_INVALID)))
                });
        }

        struct CleanupMode {
            screen: Option<Box<Screen>>,
            log: Trace,
            input: InputDeadlineOwner,
        }

        impl ModeStateScreen for CleanupMode {
            fn read_screen<R>(&self, read: impl FnOnce(&Screen) -> R) -> R {
                read(
                    self.screen
                        .as_deref()
                        .unwrap(),
                )
            }

            fn with_screen_slot<R>(&mut self, access: impl FnOnce(&mut Option<Box<Screen>>) -> R) -> R {
                access(&mut self.screen)
            }
        }

        fn free_mode(context: &mut ModeCtx<'_>, (): ()) {
            let state = context.state::<CleanupMode>();
            let state = state.borrow();
            let ui = context.ui();
            assert_eq!(ui.with_pane_ui(context.pane_key(), |ui| ui.has_prompt()), Some(false));
            let mux = ui.mux();
            mux.with_registry_and_pane_process_mut(|registry, processes| {
                let mut screens = mux
                    .screens()
                    .borrow_mut();
                let screen = screens
                    .get_mut(context.pane_key())
                    .unwrap();
                let pane = registry
                    .pane_mut(context.pane_key())
                    .unwrap();
                assert!(
                    pane.flags()
                        .contains(PaneFlags::DESTROYED)
                );
                assert!(
                    ui.with_pane_ui(context.pane_key(), |ui| ui
                        .mode_ids()
                        .is_empty())
                        .unwrap(),
                    "stack removal precedes free"
                );
                assert!(
                    !screen
                        .sync_dirty_rows_mut()
                        .is_empty(),
                    "parser cleanup must follow modes"
                );
                assert!(
                    processes
                        .get(context.pane_key())
                        .unwrap()
                        .io()
                        .has_pending_resizes()
                );
                assert!(
                    processes
                        .get(context.pane_key())
                        .unwrap()
                        .io()
                        .descriptor()
                        .is_some()
                        && processes
                            .get(context.pane_key())
                            .unwrap()
                            .io()
                            .pipe_descriptor()
                            .is_some()
                );
                assert!(
                    pane.pending_lifecycle()
                        .is_none()
                );
            });
            assert_eq!(
                ui.emulator()
                    .with_input_parser(state.input, |_| ()),
                Some(())
            );
            let deadlines = mux
                .deadlines()
                .records()
                .borrow();
            assert!(deadlines.is_armed(DeadlineOwner::Pane(context.pane_key()), DeadlineKind::PaneResize));
            state
                .log
                .borrow_mut()
                .push("mode free");
        }

        static CLEANUP_MODE: ModeFixture =
            ModeFixture::new(&CLEANUP_MODE, c"cleanup-trace-mode", WindowPanesFlags::empty(), free_mode);

        /// Given a waiting pane with prompt, mode and parser, when explicitly destroyed,
        /// then detach precedes reentrant UI cleanup and parser/deadline/resize cleanup precedes reclaim admission.
        #[test]
        fn explicit_destroy_detaches_before_prompt_and_modes_then_cleans_parser_before_reclaim() {
            run_role(|| async {
                // Given
                let owner = test_core();
                let core = owner.shared_state();
                let mux = core.mux_borrow();
                let ui = core.ui_borrow();
                let clients = core.client_borrow();
                let key = test_support::pane(&core, Size::default());
                let mut peers = install_endpoints(&core, key);
                let log: Trace = Rc::new(RefCell::new(Vec::new()));
                let parser = core
                    .server_borrow()
                    .with_input(None, |input| InputParserHandle::new(input, InputOwner::Pane(key)));
                let input = parser.owner();
                let instance = ui.new_mode_instance();
                let (mode, state) = ModeState::new(
                    CleanupMode {
                        screen: Some(Box::default()),
                        log: Rc::clone(&log),
                        input,
                    },
                    false,
                );
                drop(state);
                let entry = mux.with_registry_and_pane_process_mut(|registry, processes| {
                    let mut screens = mux
                        .screens()
                        .borrow_mut();
                    let screen = screens
                        .get_mut(key)
                        .unwrap();
                    let pane = registry
                        .pane_mut(key)
                        .unwrap();
                    assert!(
                        screen
                            .install_input_parser(parser)
                            .is_none()
                    );
                    screen
                        .sync_dirty_rows_mut()
                        .push(true);
                    pane.queue_resize(
                        processes
                            .get_mut(key)
                            .unwrap()
                            .io_mut(),
                        1,
                        1,
                    );
                    let mut entry = WindowModeEntry::new(pane, None, CLEANUP_MODE.descriptor(), instance);
                    entry.install_state(mode);
                    entry.finish_initialization();
                    entry
                });
                ui.with_pane_ui_mut(key, |ui| ui.insert_mode_entry(0, entry));
                mux.deadlines()
                    .arm(
                        DeadlineOwner::Pane(key),
                        DeadlineKind::PaneResize,
                        mux.deadlines()
                            .new_deadline_order(),
                        tokio::time::Instant::now() + Duration::from_secs(60),
                    );
                let mut driver = RoleDriver::start(owner).unwrap();
                let wait = clients
                    .admission()
                    .append(None, crate::command::test_support::waiting_command(&core));
                assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 0);
                assert_eq!(
                    clients
                        .queue()
                        .running(crate::queue::QueueOwner::Global),
                    None
                );
                mux.with_pane_process_mut(key, |record| {
                    record
                        .process_mut()
                        .set_wait_item(Some(wait))
                })
                .unwrap();
                let cleanup = Arc::downgrade(&core);
                let callback_log = Rc::clone(&log);
                install_prompt(&core, key, move || {
                    let core = cleanup
                        .upgrade()
                        .unwrap();
                    let ui = core.ui_borrow();
                    assert_eq!(
                        core.client_borrow()
                            .queue()
                            .running(crate::queue::QueueOwner::Global),
                        Some(wait)
                    );
                    assert_eq!(ui.with_pane_ui(key, |ui| ui.has_prompt()), Some(false));
                    core.mux_borrow()
                        .with_registry(|registry| {
                            let screens = core
                                .mux_borrow()
                                .screens()
                                .borrow();
                            let screen = screens
                                .get(key)
                                .unwrap();
                            let pane = registry
                                .pane(key)
                                .unwrap();
                            assert_eq!(registry.pane_key_by_id(pane.id()), None);
                            assert!(
                                pane.flags()
                                    .contains(PaneFlags::DESTROYED)
                            );
                            assert_eq!(
                                ui.with_pane_ui(key, |ui| ui.mode_count())
                                    .unwrap(),
                                1
                            );
                            assert!(
                                screen
                                    .input_parser_owner()
                                    .is_some()
                            );
                            assert!(
                                pane.pending_lifecycle()
                                    .is_none()
                            );
                            assert_eq!(registry.pane_pins(key), Some(1));
                        });
                    for peer in &mut peers {
                        assert_eq!(
                            peer.read(&mut [0])
                                .unwrap_err()
                                .kind(),
                            ErrorKind::WouldBlock
                        );
                    }
                    assert_eq!(
                        ui.emulator()
                            .with_input_parser(input, |_| ()),
                        Some(())
                    );
                    callback_log
                        .borrow_mut()
                        .extend(["wait continued at prompt", "identity detached at prompt", "prompt on_free"]);
                });

                // When
                crate::server::window_lifecycle::destroy_pane(core.server_borrow(), key);

                // Then: snapshots here do not imply a total order between these non-callback steps.
                assert_eq!(
                    ui.emulator()
                        .with_input_parser(input, |_| ()),
                    None
                );
                assert_eq!(crate::emulator::test_support::input::registered_parser_count(&core), 0);
                log.borrow_mut()
                    .push("parser unregistered after destroy");
                assert!(
                    !mux.deadlines()
                        .is_armed(DeadlineOwner::Pane(key), DeadlineKind::PaneResize)
                );
                log.borrow_mut()
                    .push("pane deadlines removed after destroy");
                mux.with_registry_and_pane_process_mut(|registry, processes| {
                    let mut screens = mux
                        .screens()
                        .borrow_mut();
                    let screen = screens
                        .get_mut(key)
                        .unwrap();
                    let pane = registry
                        .pane_mut(key)
                        .unwrap();
                    assert!(
                        screen
                            .sync_dirty_rows_mut()
                            .is_empty()
                    );
                    assert!(
                        !processes
                            .get(key)
                            .unwrap()
                            .io()
                            .has_pending_resizes()
                    );
                    assert!(
                        screen
                            .input_parser_owner()
                            .is_none()
                    );
                    assert!(
                        processes
                            .get(key)
                            .unwrap()
                            .io()
                            .descriptor()
                            .is_some()
                            && processes
                                .get(key)
                                .unwrap()
                                .io()
                                .pipe_descriptor()
                                .is_some()
                    );
                    assert!(
                        pane.pending_lifecycle()
                            .is_some()
                    );
                });
                log.borrow_mut()
                    .extend(["resizes cleared after destroy", "Reclaim pending"]);
                assert!(!driver.has_deferred_frees());
                assert_eq!(
                    *log.borrow(),
                    [
                        "wait continued at prompt",
                        "identity detached at prompt",
                        "prompt on_free",
                        "mode free",
                        "parser unregistered after destroy",
                        "pane deadlines removed after destroy",
                        "resizes cleared after destroy",
                        "Reclaim pending"
                    ]
                );
                crate::command::pane_lifecycle::dispatch_lifecycle(
                    core.command_borrow(),
                    &mut driver.io_context(),
                );
                driver.dispatch_deferred_frees();
                // The continued waiter stays queued until the queue runs; drop requires an empty queue.
                assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 0);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Runs the real server lifecycle, observing descriptor closure at each notification boundary.
        fn server_destroy_trace(status_ready: bool, remain: bool) -> Vec<&'static str> {
            run_role(|| async {
                let owner = test_core();
                let core = owner.shared_state();
                let mux = core.mux_borrow();
                let (_, key, _) = crate::mux::layout::test_support::split_window(&core, 81, 24);
                let peers = Rc::new(RefCell::new(install_endpoints(&core, key)));
                mux.with_registry_and_pane_process_mut(|registry, processes| {
                    let pane = registry
                        .pane_mut(key)
                        .unwrap();
                    if status_ready {
                        pane.record_exit_status(
                            processes
                                .get_mut(key)
                                .unwrap()
                                .process_mut(),
                            7 << 8,
                        );
                    }
                    pane.options_mut()
                        .set_number(b"remain-on-exit", i64::from(remain));
                    pane.options_mut()
                        .set_string(b"remain-on-exit-format", b"", false);
                });
                let log: Trace = Rc::new(RefCell::new(Vec::new()));
                let mut sinks = Vec::new();
                for (name, label) in
                    [(b"pane-died".as_slice(), "PaneDied"), (b"pane-exited".as_slice(), "PaneExited")]
                {
                    let callback_log = Rc::clone(&log);
                    let callback_peers = Rc::clone(&peers);
                    sinks.push(
                        Events::new(
                            core.events_borrow()
                                .dispatch(),
                        )
                        .add_sink(
                            name,
                            probe::sink(move |event| {
                                let mux = event
                                    .server()
                                    .mux();
                                mux.with_registry_and_pane_process(|registry, processes| {
                                    let pane = registry
                                        .pane(key)
                                        .unwrap();
                                    assert!(
                                        processes
                                            .get(key)
                                            .unwrap()
                                            .io()
                                            .endpoint()
                                            .is_none()
                                            && processes
                                                .get(key)
                                                .unwrap()
                                                .io()
                                                .pipe_endpoint()
                                                .is_none()
                                    );
                                    assert!(
                                        !pane
                                            .flags()
                                            .contains(PaneFlags::DESTROYED)
                                    );
                                    assert!(
                                        pane.flags()
                                            .contains(PaneFlags::STATUSREADY)
                                    );
                                    assert_eq!(registry.pane_key_by_id(pane.id()), Some(key));
                                    assert_eq!(
                                        processes
                                            .get(key)
                                            .unwrap()
                                            .process()
                                            .dead_time()
                                            .is_some(),
                                        remain
                                    );
                                });
                                for peer in callback_peers
                                    .borrow_mut()
                                    .iter_mut()
                                {
                                    assert_eq!(
                                        peer.read(&mut [0])
                                            .unwrap(),
                                        0
                                    );
                                }
                                callback_log
                                    .borrow_mut()
                                    .extend([
                                        "PTY closed at notification",
                                        "pipe closed at notification",
                                        label,
                                    ]);
                            }),
                        ),
                    );
                }
                let callback_log = Rc::clone(&log);
                let cleanup = Arc::downgrade(&core);
                install_prompt(&core, key, move || {
                    let core = cleanup
                        .upgrade()
                        .unwrap();
                    core.mux_borrow()
                        .with_registry_and_pane_process(|registry, processes| {
                            let pane = registry
                                .pane(key)
                                .unwrap();
                            assert!(
                                processes
                                    .get(key)
                                    .unwrap()
                                    .io()
                                    .endpoint()
                                    .is_none()
                                    && processes
                                        .get(key)
                                        .unwrap()
                                        .io()
                                        .pipe_endpoint()
                                        .is_none()
                            );
                            assert_eq!(
                                pane.flags()
                                    .contains(PaneFlags::DESTROYED),
                                status_ready && !remain
                            );
                            assert_eq!(
                                registry.pane_key_by_id(pane.id()),
                                if status_ready && !remain { None } else { Some(key) }
                            );
                        });
                    callback_log
                        .borrow_mut()
                        .push(if status_ready && !remain {
                            "prompt on_free"
                        } else {
                            "retained prompt cleanup"
                        });
                });
                let mut driver = RoleDriver::start(owner).unwrap();
                crate::server::ServerActions::new(core.server_borrow()).destroy_pane(key, true);
                assert!(
                    log.borrow()
                        .is_empty()
                );
                crate::command::pane_lifecycle::dispatch_lifecycle(
                    core.command_borrow(),
                    &mut driver.io_context(),
                );
                if status_ready && !remain {
                    assert_eq!(mux.with_registry(|registry| registry.pane_pins(key)), Some(0));
                    assert!(driver.has_deferred_frees());
                    log.borrow_mut()
                        .push("DeferredFree queued");
                    driver.dispatch_deferred_frees();
                    assert!(mux.with_registry(|registry| {
                        registry
                            .pane(key)
                            .is_none()
                    }));
                    log.borrow_mut()
                        .push("pane reclaimed");
                } else {
                    let ui = core.ui_borrow();
                    assert_eq!(ui.with_pane_ui(key, |ui| ui.has_prompt()), Some(true));
                    mux.with_registry_and_pane_process(|registry, processes| {
                        let pane = registry
                            .pane(key)
                            .unwrap();
                        assert!(
                            processes
                                .get(key)
                                .unwrap()
                                .io()
                                .endpoint()
                                .is_none()
                                && processes
                                    .get(key)
                                    .unwrap()
                                    .io()
                                    .pipe_endpoint()
                                    .is_none()
                        );
                        assert!(
                            pane.pending_lifecycle()
                                .is_none()
                        );
                        assert_eq!(registry.pane_pins(key), Some(1));
                    });
                    log.borrow_mut()
                        .push("pane retained");
                    // Explicit fixture cleanup follows the policy boundary, with no leaked prompt owner.
                    let prompt = ui.with_pane_ui_mut(key, |ui| ui.take_prompt());
                    if let Some(Some((prompt, _))) = prompt {
                        prompt
                            .free()
                            .release(
                                core.client_borrow()
                                    .queue(),
                                core.client_borrow()
                                    .pins(),
                                ui.prompt()
                                    .panes(),
                            );
                    }
                }
                for sink in sinks {
                    Events::new(
                        core.events_borrow()
                            .dispatch(),
                    )
                    .remove_sink(sink);
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
                log.borrow()
                    .clone()
            })
            .unwrap()
        }

        /// Given a status-ready remaining pane, when server destruction closes it, then FD closure precedes PaneDied.
        #[test]
        fn server_destroy_closes_both_descriptors_before_pane_died() {
            // Given / When
            let log = server_destroy_trace(true, true);
            // Then
            assert_eq!(
                log,
                [
                    "PTY closed at notification",
                    "pipe closed at notification",
                    "PaneDied",
                    "pane retained",
                    "retained prompt cleanup"
                ]
            );
        }

        /// Given a status-ready exiting pane, when server destruction closes it, then notification precedes detach and deferred reclaim.
        #[test]
        fn server_destroy_closes_both_descriptors_before_pane_exited_and_model_cleanup() {
            // Given / When
            let log = server_destroy_trace(true, false);
            // Then
            assert_eq!(
                log,
                [
                    "PTY closed at notification",
                    "pipe closed at notification",
                    "PaneExited",
                    "prompt on_free",
                    "DeferredFree queued",
                    "pane reclaimed"
                ]
            );
        }

        /// Given a pane without wait status, when its server close completes, then no exit notification or model cleanup runs.
        #[test]
        fn server_destroy_without_status_closes_descriptors_but_does_not_notify() {
            // Given / When
            let log = server_destroy_trace(false, false);
            // Then
            assert_eq!(log, ["pane retained", "retained prompt cleanup"]);
        }

        /// Given an open pane without wait status, when PTY EOF arrives first, then EXITED alone permits closure but not notification.
        #[test]
        fn pty_eof_first_preserves_missing_status_until_later_reap_policy() {
            run_role(|| async {
                // Given
                let owner = test_core();
                let core = owner.shared_state();
                let mux = core.mux_borrow();
                let (_, key, _) = crate::mux::layout::test_support::split_window(&core, 81, 24);
                let [pty_peer, mut pipe_peer] = install_endpoints(&core, key);
                let log: Trace = Rc::new(RefCell::new(Vec::new()));
                let callback_log = Rc::clone(&log);
                let sink = Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .add_sink(
                    b"pane-died",
                    probe::sink(move |event| {
                        let mux = event
                            .server()
                            .mux();
                        mux.with_registry_and_pane_process(|registry, processes| {
                            let pane = registry
                                .pane(key)
                                .unwrap();
                            assert_eq!(
                                processes
                                    .get(key)
                                    .unwrap()
                                    .process()
                                    .exit_status(),
                                9 << 8
                            );
                            assert!(
                                processes
                                    .get(key)
                                    .unwrap()
                                    .io()
                                    .endpoint()
                                    .is_none()
                                    && processes
                                        .get(key)
                                        .unwrap()
                                        .io()
                                        .pipe_endpoint()
                                        .is_none()
                            );
                            assert!(
                                pane.flags()
                                    .contains(PaneFlags::STATUSREADY | PaneFlags::STATUSDRAWN)
                            );
                        });
                        callback_log
                            .borrow_mut()
                            .push("PaneDied after status");
                    }),
                );
                let mut driver = RoleDriver::start(owner).unwrap();
                let source = mux.with_registry_and_pane_process_mut(|registry, processes| {
                    let pane = registry
                        .pane_mut(key)
                        .unwrap();
                    assert!(
                        !pane.is_destroy_ready(
                            processes
                                .get(key)
                                .unwrap()
                                .io(),
                            processes
                                .get(key)
                                .unwrap()
                                .process()
                                .wait_item(),
                            processes
                                .get(key)
                                .unwrap()
                                .process()
                                .editor_pending()
                        ),
                        "EXITED is required"
                    );
                    let mut io = driver.io_context();
                    let (resources, ready) = io
                        .io()
                        .resources_and_endpoint_ready();
                    let record = processes
                        .get_mut(key)
                        .unwrap();
                    let endpoint = record
                        .io_mut()
                        .endpoint_mut()
                        .unwrap();
                    endpoint.open(resources, ready);
                    processes
                        .get(key)
                        .unwrap()
                        .io()
                        .endpoint()
                        .unwrap()
                        .source()
                        .unwrap()
                });

                // When: service a real EOF, then route the terminal event through the production path.
                drop(pty_peer);
                let mut terminal = None;
                for _ in 0..16 {
                    driver.dispatch_endpoint_turn(|_, ready| {
                        if ready != source {
                            return;
                        }
                        terminal = mux
                            .with_pane_process_mut(key, |record| {
                                record
                                    .io_mut()
                                    .endpoint_mut()
                                    .unwrap()
                                    .service()
                                    .into_iter()
                                    .flatten()
                                    .find(|event| {
                                        matches!(
                                            event,
                                            EndpointEvent::Terminal {
                                                cause: JobTerminalCause::Eof
                                            }
                                        )
                                    })
                            })
                            .flatten();
                    });
                    if terminal.is_some() {
                        break;
                    }
                    tokio::time::timeout(Duration::from_millis(250), driver.wait_for_progress())
                        .await
                        .unwrap()
                        .unwrap();
                }
                let event = terminal.expect("real PTY-slot EOF");
                window_pane_endpoint_event(core.server_borrow(), key, source, &event);
                mux.with_registry_and_pane_process(|registry, processes| {
                    let pane = registry
                        .pane(key)
                        .unwrap();
                    assert!(
                        pane.flags()
                            .contains(PaneFlags::EXITED)
                    );
                    assert!(
                        !pane
                            .flags()
                            .contains(PaneFlags::STATUSREADY)
                    );
                    let process = processes
                        .get(key)
                        .unwrap()
                        .process();
                    assert_eq!(process.exit_status(), 0);
                    assert!(
                        pane.is_destroy_ready(
                            processes
                                .get(key)
                                .unwrap()
                                .io(),
                            process.wait_item(),
                            process.editor_pending()
                        )
                    );
                    assert!(
                        pane.pending_lifecycle()
                            .is_some()
                    );
                });
                log.borrow_mut()
                    .push("EOF sets EXITED without status");
                crate::command::pane_lifecycle::dispatch_lifecycle(
                    core.command_borrow(),
                    &mut driver.io_context(),
                );
                assert_eq!(
                    pipe_peer
                        .read(&mut [0])
                        .unwrap(),
                    0
                );
                assert_eq!(*log.borrow(), ["EOF sets EXITED without status"]);
                log.borrow_mut()
                    .push("close without notification");

                // Then: the real reaper entry is tested in the role module; here apply its POD status and policy.
                mux.with_registry_and_pane_process_mut(|registry, processes| {
                    let pane = registry
                        .pane_mut(key)
                        .unwrap();
                    pane.record_exit_status(
                        processes
                            .get_mut(key)
                            .unwrap()
                            .process_mut(),
                        9 << 8,
                    );
                    pane.options_mut()
                        .set_number(b"remain-on-exit", 1);
                    pane.options_mut()
                        .set_string(b"remain-on-exit-format", b"", false);
                });
                log.borrow_mut()
                    .push("later raw status recorded");
                crate::server::ServerActions::new(core.server_borrow()).destroy_pane(key, true);
                crate::command::pane_lifecycle::dispatch_lifecycle(
                    core.command_borrow(),
                    &mut driver.io_context(),
                );
                assert_eq!(
                    *log.borrow(),
                    [
                        "EOF sets EXITED without status",
                        "close without notification",
                        "later raw status recorded",
                        "PaneDied after status"
                    ]
                );
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .remove_sink(sink);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given retained pane storage with live screens, when reclaim sees pins then zero pins,
        /// then the first call is untouched and the final owner drops before its destroyed parent is reclaimed.
        #[test]
        fn final_reclaim_preserves_pinned_storage_and_frees_screens_before_owner_and_parent() {
            // Given
            let core = test_core();
            let mux = core.mux_borrow();
            let ui = core.ui_borrow();
            crate::config::test_support::install_non_command_defaults(&core);
            let key = test_support::pane(&core, Size::default());
            let parser = core
                .server_borrow()
                .with_input(None, |input| InputParserHandle::new(input, InputOwner::Pane(key)));
            let input = parser.owner();
            let characters_before = Rc::strong_count(
                core.format_borrow()
                    .characters(),
            );
            let mut base = Screen::default();
            let mut status = Screen::default();
            base.init(ui.screen_resources(), 2, 2, 0);
            status.init(ui.screen_resources(), 2, 1, 0);
            ui.with_pane_ui_mut(key, |ui| {
                ui.border_status_line_mut()
                    .cache_expanded(Some(BString::from("border")));
            });
            let window = mux.with_registry_and_screens_mut(|registry, screens| {
                let pane = registry
                    .pane_mut(key)
                    .unwrap();
                let screen = screens
                    .get_mut(key)
                    .unwrap();
                assert!(
                    screen
                        .install_input_parser(parser)
                        .is_none()
                );
                *screen.base_mut() = base;
                *screen.status_screen_mut() = status;
                let parent = pane
                    .window_key()
                    .unwrap();
                registry.detach_pane_index(key);
                registry.detach_window_index(parent);
                registry
                    .window_mut(parent)
                    .unwrap()
                    .mark_destroyed();
                parent
            });
            assert_eq!(
                Rc::strong_count(
                    core.format_borrow()
                        .characters()
                ),
                characters_before + 2
            );
            let log: Trace = Rc::new(RefCell::new(Vec::new()));
            let callback_log = Rc::clone(&log);
            let cleanup = Arc::downgrade(&core.shared_state());
            // A residual prompt is only an owner-drop witness, not the semantic destroy fixture: its bare
            // drop runs no `on_free`, so the observation rides on its input capture.
            let witness = crate::app::test_support::prompt_release_witness(move || {
                let core = cleanup
                    .upgrade()
                    .unwrap();
                core.mux_borrow()
                    .with_registry(|registry| {
                        assert!(
                            registry
                                .pane(key)
                                .is_none()
                        );
                        assert!(
                            registry
                                .window_storage(window)
                                .is_some()
                        );
                    });
                assert_eq!(
                    Rc::strong_count(
                        core.format_borrow()
                            .characters()
                    ),
                    characters_before
                );
                assert_eq!(
                    core.ui_borrow()
                        .with_pane_ui(key, |_| ()),
                    None
                );
                assert_eq!(crate::emulator::test_support::input::registered_parser_count(&core), 1);
                callback_log
                    .borrow_mut()
                    .extend([
                        "owner removed at drop",
                        "both screens freed at drop",
                        "owner prompt capture released while parent retained",
                    ]);
            });
            install_prompt_callbacks(&core, key, witness);

            // When / Then
            crate::server::window_lifecycle::reclaim_pane(core.server_borrow(), key);
            assert_eq!(crate::emulator::test_support::input::registered_parser_count(&core), 1);
            assert_eq!(
                ui.emulator()
                    .with_input_parser(input, |_| ()),
                Some(())
            );
            assert_eq!(ui.with_pane_ui(key, |ui| ui.has_prompt()), Some(true));
            ui.with_pane_ui_mut(key, |ui| {
                assert_eq!(
                    ui.border_status_line_mut()
                        .expanded(),
                    Some(&BString::from("border"))
                );
            });
            mux.with_registry_and_screens_mut(|registry, screens| {
                let pane = screens
                    .get_mut(key)
                    .unwrap();
                assert_eq!(
                    pane.base()
                        .grid()
                        .height(),
                    2
                );
                assert_eq!(
                    pane.status_screen()
                        .grid()
                        .height(),
                    1
                );
                assert_eq!(registry.unpin_pane(key), Ok(0));
            });
            assert!(
                log.borrow()
                    .is_empty()
            );
            log.borrow_mut()
                .push("nonzero pins leave storage untouched");
            crate::server::window_lifecycle::reclaim_pane(core.server_borrow(), key);
            assert_eq!(crate::emulator::test_support::input::registered_parser_count(&core), 0);
            assert_eq!(
                ui.emulator()
                    .with_input_parser(input, |_| ()),
                None
            );
            assert_eq!(ui.with_pane_ui(key, |_| ()), None);
            assert_eq!(mux.with_pane_process(key, |_| ()), None);
            assert_eq!(
                mux.screens()
                    .with_pane(key, |_| ()),
                None
            );
            assert!(mux.with_registry(|registry| {
                registry
                    .window_storage(window)
                    .is_none()
            }));
            log.borrow_mut()
                .push("destroyed parent reclaimed");
            assert_eq!(
                *log.borrow(),
                [
                    "nonzero pins leave storage untouched",
                    "owner removed at drop",
                    "both screens freed at drop",
                    "owner prompt capture released while parent retained",
                    "destroyed parent reclaimed"
                ]
            );
        }

        /// Given a destroyed pane with queued teardown actions, when closure completes,
        /// then pending work detaches before initial-pin release and zero pins only enqueue deferred reclaim.
        #[test]
        fn destroyed_completion_removes_pending_fifo_before_unpin_and_defers_final_reclaim() {
            run_role(|| async {
                // Given
                let owner = test_core();
                let core = owner.shared_state();
                let mux = core.mux_borrow();
                let key = test_support::pane(&core, Size::default());
                let mut peers = install_endpoints(&core, key);
                let log: Trace = Rc::new(RefCell::new(Vec::new()));
                assert_eq!(mux.with_registry(|registry| registry.pane_pins(key)), Some(1));
                let mut driver = RoleDriver::start(owner).unwrap();
                crate::server::window_lifecycle::destroy_pane(core.server_borrow(), key);
                Panes::enqueue_pane_lifecycle(mux, key, PaneCloseAction::PipeClose);
                Panes::enqueue_pane_lifecycle(
                    mux,
                    key,
                    PaneCloseAction::ServerDestroy {
                        notify: true,
                    },
                );

                // When
                crate::command::pane_lifecycle::dispatch_lifecycle(
                    core.command_borrow(),
                    &mut driver.io_context(),
                );

                // Then
                mux.with_registry_and_pane_process(|registry, processes| {
                    let pane = registry
                        .pane(key)
                        .unwrap();
                    assert!(
                        pane.pending_lifecycle()
                            .is_none()
                    );
                    assert!(
                        processes
                            .get(key)
                            .unwrap()
                            .io()
                            .endpoint()
                            .is_none()
                            && processes
                                .get(key)
                                .unwrap()
                                .io()
                                .pipe_endpoint()
                                .is_none()
                    );
                    assert_eq!(registry.pane_pins(key), Some(0));
                });
                for peer in &mut peers {
                    assert_eq!(
                        peer.read(&mut [0])
                            .unwrap(),
                        0
                    );
                }
                log.borrow_mut()
                    .extend([
                        "endpoints closed at completion",
                        "pending FIFO removed at completion",
                        "initial pin released",
                    ]);
                assert!(mux.with_registry(|registry| {
                    registry
                        .pane(key)
                        .is_some()
                }));
                assert!(driver.has_deferred_frees());
                log.borrow_mut()
                    .push("zero pins enqueue DeferredFree without reclaim");
                driver.dispatch_deferred_frees();
                assert!(mux.with_registry(|registry| {
                    registry
                        .pane(key)
                        .is_none()
                }));
                log.borrow_mut()
                    .push("DeferredFree reclaims pane");
                assert_eq!(
                    *log.borrow(),
                    [
                        "endpoints closed at completion",
                        "pending FIFO removed at completion",
                        "initial pin released",
                        "zero pins enqueue DeferredFree without reclaim",
                        "DeferredFree reclaims pane"
                    ]
                );
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    mod focus {
        use super::*;
        use std::cell::Cell as Flag;

        mod notifications {
            use super::*;
            use crate::events::probe;

            /// A registered, pinned window with one focused pane and no attached client.
            fn focused_pane(core: &CoreState) -> PaneKey {
                core.mux_borrow()
                    .with_registry_mut(|registry| {
                        let window = Box::new(test_support::window(core, Size::default()));
                        let window = WindowRegistryMut::new(registry).create_window(window);
                        registry
                            .pin_window(window)
                            .unwrap();
                        let settings =
                            crate::mux::emulator_settings::default_emulator_settings().window_defaults;
                        let mut pane = Box::new(Pane::new(core.mux_borrow(), window, 0, 0, settings).0);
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

            /// Given an inactive pane, when focus is queried, then no client snapshot is constructed.
            #[test]
            fn inactive_panes_do_not_construct_client_iterators() {
                // Given
                let core = crate::app::core::test_support::test_core();
                let pane = focused_pane(&core);
                core.mux_borrow()
                    .with_registry_mut(|models| {
                        let window = models
                            .pane(pane)
                            .unwrap()
                            .window_key()
                            .unwrap();
                        models
                            .window_mut(window)
                            .unwrap()
                            .set_active_key(None);
                    });

                // When / Then
                core.mux_borrow()
                    .with_registry(|models| {
                        assert!(
                            !models
                                .pane(pane)
                                .unwrap()
                                .should_focus(models, false, || -> std::iter::Empty<PaneClientFacts> {
                                    panic!("inactive pane constructed a client snapshot")
                                })
                        );
                    });
            }

            /// A caller-supplied menu suppresses focus before any client snapshot is constructed.
            #[test]
            fn panes_with_menus_do_not_construct_client_iterators() {
                let core = crate::app::core::test_support::test_core();
                let pane = focused_pane(&core);
                core.mux_borrow()
                    .with_registry(|models| {
                        assert!(
                            !models
                                .pane(pane)
                                .unwrap()
                                .should_focus(models, true, || -> std::iter::Empty<PaneClientFacts> {
                                    panic!("window menu constructed a client snapshot")
                                })
                        );
                    });
            }

            /// Given a focused pane without a client, when focus changes, then sinks see the old flag before commit.
            #[test]
            fn sinks_see_the_old_flag_and_can_reenter_the_registry() {
                // Given
                let core = crate::app::core::test_support::test_core();
                let pane = focused_pane(&core);
                let observed = Rc::new(Flag::new(false));
                let seen = Rc::clone(&observed);
                let sink = Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .add_sink(
                    b"pane-focus-out",
                    probe::sink(move |context| {
                        let mux = context
                            .server()
                            .mux();
                        mux.with_registry(|registry| {
                            let pane = registry
                                .pane(pane)
                                .unwrap();
                            seen.set(
                                pane.flags()
                                    .contains(PaneFlags::FOCUSED),
                            );
                        });
                    }),
                );

                // When
                crate::server::pane_focus::update_pane_focus(core.server_borrow(), Some(pane));

                // Then
                assert!(observed.get(), "the sink must observe the pre-notification focus flag");
                core.mux_borrow()
                    .with_registry(|registry| {
                        let pane = registry
                            .pane(pane)
                            .unwrap();
                        assert!(
                            !pane
                                .flags()
                                .contains(PaneFlags::FOCUSED)
                        );
                    });
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .remove_sink(sink);
            }

            /// Given an absent or exited pane, when focus is updated, then no notification or flag change occurs.
            #[test]
            fn absent_and_exited_panes_leave_focus_unchanged() {
                // Given
                let core = crate::app::core::test_support::test_core();
                let pane = focused_pane(&core);
                core.mux_borrow()
                    .with_registry_mut(|registry| {
                        registry
                            .pane_mut(pane)
                            .unwrap()
                            .insert_flags(PaneFlags::EXITED)
                    });

                // When
                crate::server::pane_focus::update_window_focus(core.server_borrow(), None);
                crate::server::pane_focus::update_pane_focus(core.server_borrow(), None);
                crate::server::pane_focus::update_pane_focus(core.server_borrow(), Some(pane));

                // Then
                core.mux_borrow()
                    .with_registry(|registry| {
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
        use crate::mux::ModelRegistry;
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
            assert_eq!(registry.pane_pins(key), Some(1));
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

        /// Production creation registers spawn identity, detach retains it, and final reclamation takes it.
        #[test]
        fn process_companion_lives_until_final_pane_reclaim() {
            let core = crate::app::core::test_support::test_core();
            let mux = core.mux_borrow();
            let (_, key, _) = crate::mux::layout::test_support::split_window(&core, 80, 24);
            assert_eq!(
                mux.with_pane_process(key, |record| record
                    .process()
                    .pid()),
                Some(0)
            );
            mux.with_pane_process_mut(key, |record| {
                record
                    .process_mut()
                    .set_pid(42)
            })
            .unwrap();
            mux.with_registry_mut(|registry| {
                registry.detach_pane_index(key);
                assert_eq!(registry.pane_pins(key), Some(1));
            });
            crate::server::window_lifecycle::reclaim_pane(core.server_borrow(), key);
            assert_eq!(
                mux.with_pane_process(key, |record| record
                    .process()
                    .pid()),
                Some(42)
            );
            mux.with_registry_mut(|registry| {
                assert_eq!(registry.unpin_pane(key), Ok(0));
            });
            crate::server::window_lifecycle::reclaim_pane(core.server_borrow(), key);
            assert_eq!(
                mux.with_pane_process(key, |record| record
                    .process()
                    .pid()),
                None
            );
            assert!(mux.with_registry(|registry| {
                registry
                    .pane(key)
                    .is_none()
            }));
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
                    let third = crate::server::pane_create::add_pane(
                        core.server_borrow(),
                        window,
                        None,
                        0,
                        SpawnFlags::FULLSIZE,
                    );
                    let panes = [left, right, third];

                    // When
                    let added = crate::server::pane_create::add_pane(
                        core.server_borrow(),
                        window,
                        Some(panes[1]),
                        0,
                        flags,
                    );

                    // Then
                    core.mux_borrow()
                        .with_registry(|registry| {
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
                let modal = crate::server::pane_create::add_pane(
                    core.server_borrow(),
                    window,
                    Some(tiled),
                    0,
                    SpawnFlags::FLOATING,
                );
                core.mux_borrow()
                    .with_registry_mut(|registry| {
                        registry
                            .window_mut(window)
                            .unwrap()
                            .begin_modal(modal)
                    });

                // When
                let added = crate::server::pane_create::add_pane(
                    core.server_borrow(),
                    window,
                    Some(tiled),
                    0,
                    SpawnFlags::FLOATING,
                );

                // Then
                core.mux_borrow()
                    .with_registry(|registry| {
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
            test_support::pending_pane_keeps_destroyed_window_storage_but_not_identity();
        }
    }

    mod scrollbar {
        use super::*;

        /// Visibility transitions and expiry redraw the displaying client; hidden and disabled paths do not.
        #[test]
        fn visibility_and_expiry_request_exact_window_redraw() {
            use crate::emulator::test_support::input::PaneFixture;
            use crate::mux::window::{ScrollbarMode, ScrollbarPosition};
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let core = fixture.core();
            let mux = core.mux_borrow();
            let clients = core.client_borrow();
            let pane = fixture.pane();
            let window = mux.with_registry(|registry| {
                let pane = registry
                    .pane(pane)
                    .unwrap();
                pane.window_key()
                    .unwrap()
            });
            let client = clients.with_clients(|clients| clients.client_keys()[0]);
            mux.with_registry_mut(|registry| {
                registry
                    .window_mut(window)
                    .unwrap()
                    .set_scrollbar(ScrollbarMode::AutoHide, ScrollbarPosition::Right)
            });
            for operation in 0..6 {
                clients.with_clients_mut(|clients| {
                    clients
                        .client_mut(client)
                        .unwrap()
                        .apply_flags(ClientFlags::empty(), ClientFlags::ALL_REDRAW)
                });
                let mut fx = MuxEffects::new();
                match operation {
                    0 | 2 => Panes::new(mux).show_scrollbar(pane, false, &mut fx),
                    1 | 4 => Panes::new(mux).hide_scrollbar(pane, &mut fx),
                    3 => {
                        let order = mux.with_registry(|registry| {
                            let pane = registry
                                .pane(pane)
                                .unwrap();
                            pane.scrollbar_deadline_order()
                                .unwrap()
                        });
                        let now = tokio::time::Instant::now();
                        mux.deadlines()
                            .arm(DeadlineOwner::Pane(pane), DeadlineKind::PaneScrollbar, order, now);
                        let due = core
                            .pop_due(now, core.deadline_revision_cutoff())
                            .unwrap();
                        Panes::new(mux).handle_scrollbar_due(pane, due, &mut fx);
                    }
                    5 => Panes::new(mux).redraw_scrollbar(pane),
                    _ => unreachable!(),
                }
                crate::server::mux_effects::flush(core.server_borrow(), &mut fx);
                clients.with_clients(|clients| {
                    assert_eq!(
                        clients
                            .client(client)
                            .unwrap()
                            .flags()
                            & ClientFlags::ALL_REDRAW,
                        if operation < 4 {
                            ClientFlags::ALL_REDRAW
                        } else {
                            ClientFlags::empty()
                        }
                    );
                });
            }
        }

        mod scheduling {
            use super::*;

            /// Given a visible auto-hidden scrollbar, when restarted, then only its eligible pane timer is armed.
            #[test]
            fn restarting_arms_only_visible_auto_hidden_scrollbars() {
                // Given
                let runtime = crate::runtime::build_current_thread().unwrap();
                let _entered = runtime.enter();
                let core = crate::app::core::test_support::test_core();
                let mux = core.mux_borrow();
                let pane = test_support::pane(&core, Size::default());
                Panes::new(mux).set_scrollbar_visible(pane, true);
                let window = mux.with_registry_mut(|registry| {
                    let pane = registry
                        .pane_mut(pane)
                        .unwrap();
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
                    Panes::new(mux).start_scrollbar_timer(pane);
                    assert!(
                        mux.deadlines()
                            .is_armed(owner, DeadlineKind::PaneScrollbar),
                        "visible scrollbar timer"
                    );
                }
                mux.deadlines()
                    .disarm(owner, DeadlineKind::PaneScrollbar);
                Panes::new(mux).set_scrollbar_visible(pane, false);
                Panes::new(mux).start_scrollbar_timer(pane);
                assert!(
                    !mux.deadlines()
                        .is_armed(owner, DeadlineKind::PaneScrollbar),
                    "hidden scrollbar has no timer"
                );
                Panes::new(mux).set_scrollbar_visible(pane, true);
                mux.with_registry_mut(|registry| {
                    registry
                        .window_mut(window)
                        .unwrap()
                        .set_scrollbar(ScrollbarMode::On, ScrollbarPosition::Right);
                });
                Panes::new(mux).start_scrollbar_timer(pane);
                assert!(
                    !mux.deadlines()
                        .is_armed(owner, DeadlineKind::PaneScrollbar),
                    "reserved scrollbar has no timer"
                );
            }
        }
    }

    mod title {
        use crate::emulator::test_support::input::PaneFixture;
        use crate::platform::text_diagnostics::clean_name;

        /// Given the system hostname, when creating a pane, then its initial title uses the same bytes.
        #[test]
        fn new_pane_title_matches_the_kernel_hostname() {
            // Given
            let mut hostname = std::fs::read("/proc/sys/kernel/hostname").unwrap();
            assert_eq!(hostname.pop(), Some(b'\n'));
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let expected = clean_name(
                core.mux_borrow()
                    .widths(),
                &hostname,
                false,
            )
            .unwrap();
            // When / Then
            core.mux_borrow()
                .with_registry_and_screens(|_, screens| {
                    let pane = screens
                        .get(fixture.pane())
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
            let fixture = PaneFixture::new(0);
            fixture
                .core()
                .mux_borrow()
                .with_registry_and_screens_mut(|_, screens| {
                    let screen = screens
                        .get_mut(fixture.pane())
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
        use crate::ui::pane::prompt::PanePrompt;
        use crate::ui::prompt::options::PromptOptions;
        use crate::ui::prompt::{
            PromptContinuation, PromptKind, PromptResult, continuation::probe::PromptProbe,
        };

        /// Given a pane prompt, when destroyed, then cleanup can re-enter after the destroyed flag commits.
        #[test]
        fn prompt_cleanup_observes_destroyed_storage_and_no_public_identity() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let pane = test_support::pane(&core, Size::default());
            let cleaned = Rc::new(std::cell::Cell::new(false));
            let seen = Rc::clone(&cleaned);
            let cleanup = Arc::downgrade(&core.shared_state());
            let prompt = Prompt::new(
                core.ui_borrow()
                    .prompt(),
                PromptOptions {
                    continuation: Some(PromptContinuation::Probe(PromptProbe::new(
                        Box::new(|_, _, _, _| PromptResult::PROMPT_CONTINUE),
                        Some(Box::new(move || {
                            let core = cleanup
                                .upgrade()
                                .unwrap();
                            assert_eq!(
                                core.ui_borrow()
                                    .with_pane_ui(pane, |ui| ui.has_prompt()),
                                Some(false),
                                "prompt ownership is released before cleanup"
                            );
                            core.mux_borrow()
                                .with_registry(|registry| {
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
                                });
                            seen.set(true);
                        })),
                    ))),
                    ..Default::default()
                },
            );
            core.ui_borrow()
                .with_pane_ui_mut(pane, |ui| {
                    let data = Rc::new(PanePrompt::new(None, PromptKind::PROMPT_TYPE_INVALID));
                    ui.install_prompt(prompt, data)
                });

            // When
            crate::server::window_lifecycle::destroy_pane(core.server_borrow(), pane);

            // Then
            assert!(cleaned.get(), "cleanup must run once during teardown");
            assert_eq!(
                core.mux_borrow()
                    .with_registry(|registry| registry.pane_pins(pane)),
                Some(1),
                "the close barrier retains storage"
            );
            assert!(
                core.mux_borrow()
                    .with_registry(|registry| registry
                        .pane(pane)
                        .unwrap()
                        .pending_lifecycle()
                        .is_some()),
                "reclaim waits for lifecycle dispatch"
            );
        }
    }
}
