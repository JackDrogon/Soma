use std::os::unix::ffi::OsStrExt;
use std::{net, time as std_time};

use soma_config::options::option_owner::OptionOwner;
use soma_config::palette::{PANE_COLOURS, update_palette};
use soma_deadline::deadline_kind::DeadlineKind;
use soma_deadline::deadline_owner::DeadlineOwner;
use soma_deadline::deadline_state::DueDeadline;
use soma_emulator::pane_screens;
use soma_emulator::pane_screens::PaneScreens;
use soma_emulator::screen::screen::ScreenMode;
use soma_emulator::screen_resources::ScreenResources;
use soma_emulator::screen_write::synchronized_output::screen_write_stop_sync;
use soma_emulator::writer_borrow::WriterBorrow;
use soma_kernel::border::PaneBorderLines;
use soma_kernel::colour::colour_palette::ColourPalette;
use soma_kernel::deferred_free::DeferredFree;
use soma_kernel::invalidation::Invalidation;
use soma_kernel::key::key::Key;
use soma_kernel::model_key::{PaneKey, WindowKey};
use soma_kernel::pane_id::PaneId;
use soma_kernel::pane_mode_facts::PaneModeFacts;
use soma_kernel::queue_item::QueueItemId;
use soma_kernel::style::Style;
use soma_kernel::theme::ClientTheme;
use soma_platform::log::log_bytes::LogBytes;
use soma_runtime::io_resources::io_resources::IoResources;
use soma_runtime::native_endpoint::endpoint_ready_queue::EndpointReadyQueue;
use tokio::time;

use super::appearance::PaneStatus;
use super::flags::PaneFlags;
use super::pane::Pane;
use super::pane_close_set::{PaneCloseAction, PaneCloseSet, PaneLifecycleResult};
use super::pane_records::PaneRecords;
use super::pane_records_mut::PaneRecordsMut;
use super::pipe_command_request::PipeCommandRequest;
use crate::emulator_settings;
use crate::mux_borrow::MuxBorrow;
use crate::mux_effects::{MuxEffect, MuxEffects};
use crate::options::option_views::OptionViews;
use crate::spawn::owned_respawn_request::OwnedRespawnRequest;

/// Owned barrier outcome and continuation detached for execution outside registry borrows.
/// The pane still retains the remaining FIFO; release selected endpoint fields before executing
/// the action when `release_endpoints` is set, then advance or cancel the owner lifecycle.
pub struct PaneLifecycleCompletion {
    /// Pane whose active lifecycle action has reached dispatch.
    pub pane: PaneKey,
    /// Captured endpoint slots to release after successful retirement.
    pub close: PaneCloseSet,
    /// Whether the caller must detach and drop the captured endpoints before running the action.
    pub release_endpoints: bool,
    /// Whether endpoint retirement completed successfully for the dispatched action.
    pub close_succeeded: bool,
    /// Owned continuation to execute after endpoint release and outside model borrows.
    pub action: PaneCloseAction,
}

/// Resize dimensions captured by the original transition, independent of later mode callbacks.
pub struct PaneResizeFacts {
    /// Pane whose model and base screen were resized.
    pub pane: PaneKey,
    /// Parent window sampled for the resize notification.
    pub window: WindowKey,
    /// Committed pane dimensions in terminal columns and rows.
    pub size: Size,
    /// Pane dimensions in terminal columns and rows before the transition.
    pub old_size: Size,
}

/// Reclaimable model and companions detached together; the caller owns their explicit release order.
pub struct ReclaimedPane {
    /// Detached model owner retained until the caller completes ordered cleanup.
    pub owner: Pane,
    /// Detached child-process and endpoint companion, when one was registered.
    pub process: Option<PaneProcessRecord>,
    /// Detached screen companion whose screens must be freed before final release.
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
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use rustix::process::Signal;
use smallvec::SmallVec;
use soma_kernel::client_flags::ClientFlags;
use soma_kernel::geometry::Size;
use soma_platform::log::logger::log_enabled;
use soma_process::pane::editor_file::EditorFile;
use soma_process::pane::pane_io::PaneIo;
use soma_process::pane::pane_process_registry::PaneProcessRecord;

use crate::spawn::flags::SpawnFlags;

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
        let settings = emulator_settings::resolve_pane_settings(options.at(OptionOwner::Pane(pane)));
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
                        .expect("system clock is after the epoch");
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
        super::windows::Windows::new(input).update_activity(window);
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
        let settings = emulator_settings::resolve_pane_settings(options.at(OptionOwner::Window(window)));
        let (pane, screens, resize_order, _) = Pane::new(self.input, window, width, height, settings);
        let key = input.with_registry_and_pane_process_and_screens_mut(|registry, processes, records| {
            let key = PaneRecordsMut::new(registry).create_pane(pane);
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
        input
            .screens()
            .with_pane_mut(key, |pane| {
                pane.status_screen_mut()
                    .init(resources, 1, 1, 0);
                if let Ok(hostname) = net::hostname() {
                    pane.base_mut()
                        .set_title(hostname.as_bytes(), false);
                }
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
                .remove_flags(key, pane_screens::ScreenFlags::THEMECHANGED);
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
                .insert_flags(key, pane_screens::ScreenFlags::REDRAW);
        } else {
            input
                .screens()
                .insert_flags(key, pane_screens::ScreenFlags::REDRAWSCROLLBAR);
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
                .insert_flags(key, pane_screens::ScreenFlags::REDRAW);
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
        let deadline = time::Instant::now() + std_time::Duration::from_millis(u64::from(delay_milliseconds));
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
        soma_platform::log_debug!(
            "window_pane_remove_ref: %{} {}, now {}",
            id.get(),
            LogBytes::new(source),
            references
        );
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
                let killed = 128 + Signal::HUP.as_raw();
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
        soma_platform::log_debug!("pane %{} freed ({} references)", pane_id.get(), references);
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
            soma_platform::fatalx!("failed to remove pane root");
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
    soma_platform::log_debug!("{}: {}", operation, LogBytes::new(&bytes[..visible_length]));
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
        soma_platform::log_debug!(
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
        use soma_kernel::pane_buffer_offset::PaneBufferOffset;
        use soma_process::pane::pane_io::PaneIo;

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

    use soma_kernel::pane_id::PaneId;

    use super::*;
    use crate::test_fixtures::MuxFixture;
    use crate::window::appearance::{ScrollbarMode, ScrollbarPosition};
    use crate::window::pane::PaneClientFacts;

    /// Detaching a pane retains its process companion until its final pin is released.
    #[test]
    fn process_companion_lives_until_final_pane_reclaim() {
        let fixture = MuxFixture::new();
        let mux = fixture.mux();
        let (_, key, _) = fixture.split_window(80, 24);
        let panes = Panes::new(mux);
        assert_eq!(
            mux.with_pane_process(key, |record| record
                .process()
                .pid()),
            Some(None)
        );
        mux.with_pane_process_mut(key, |record| {
            record
                .process_mut()
                .set_pid(Some(42))
        })
        .unwrap();
        mux.with_registry_mut(|registry| {
            registry.detach_pane_index(key);
            assert_eq!(registry.pane_pins(key), Some(1));
        });

        drop(panes.take_reclaimable_pane(key));
        assert_eq!(
            mux.with_pane_process(key, |record| record
                .process()
                .pid()),
            Some(Some(42))
        );
        mux.with_registry_mut(|registry| {
            assert_eq!(registry.unpin_pane(key), Ok(0));
        });
        drop(panes.take_reclaimable_pane(key));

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

    mod focus {
        use super::*;

        mod notifications {
            use super::*;

            /// Given an inactive pane, when focus is queried, then no client snapshot is constructed.
            #[test]
            fn inactive_panes_do_not_construct_client_iterators() {
                use std::iter;

                use crate::test_fixtures;
                // Given
                let fixture = MuxFixture::bare();
                let pane = test_fixtures::focused_pane(fixture.mux());
                fixture
                    .mux()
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
                fixture
                    .mux()
                    .with_registry(|models| {
                        assert!(
                            !models
                                .pane(pane)
                                .unwrap()
                                .should_focus(models, false, || -> iter::Empty<PaneClientFacts> {
                                    panic!("inactive pane constructed a client snapshot")
                                })
                        );
                    });
            }

            /// A caller-supplied menu suppresses focus before any client snapshot is constructed.
            #[test]
            fn panes_with_menus_do_not_construct_client_iterators() {
                use std::iter;

                use crate::test_fixtures;
                let fixture = MuxFixture::bare();
                let pane = test_fixtures::focused_pane(fixture.mux());
                fixture
                    .mux()
                    .with_registry(|models| {
                        assert!(
                            !models
                                .pane(pane)
                                .unwrap()
                                .should_focus(models, true, || -> iter::Empty<PaneClientFacts> {
                                    panic!("window menu constructed a client snapshot")
                                })
                        );
                    });
            }
        }
    }

    mod lifecycle {
        use soma_platform::osdep_linux::has_pending_data as pane_descriptor_has_data;

        use super::*;
        use crate::model_registry::ModelRegistry;
        use crate::test_fixtures::window_empty;

        mod descriptor_data {
            use std::io::{Read, Write};
            use std::os::fd::AsFd;

            use super::*;

            /// Given a live stream, when bytes arrive and are drained, then only unread bytes count as data.
            #[test]
            fn unread_bytes_gate_destruction_but_eof_does_not() {
                use std::os::unix::net;
                // Given
                let (mut reader, mut writer) = net::UnixStream::pair().unwrap();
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
                use std::fs;
                // Given
                let file = fs::File::open("/dev/null").unwrap();
                // When / Then
                assert!(!pane_descriptor_has_data(file.as_fd()));
            }
        }

        #[test]
        fn pane_registration_and_pins_gate_reclaim() {
            let mut registry = ModelRegistry::new();
            let key = PaneRecordsMut::new(&mut registry).create_pane(Pane::empty());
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

        #[test]
        fn losing_modal_pane_restores_history_and_commits_changed_flag() {
            let mut registry = ModelRegistry::new();
            let window_key = registry
                .window_registry_mut()
                .create_window(window_empty());
            let previous = PaneRecordsMut::new(&mut registry).create_pane(Pane::empty());
            let modal = PaneRecordsMut::new(&mut registry).create_pane(Pane::empty());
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
    }

    mod scrollbar {
        use super::*;

        mod scheduling {
            use super::*;

            /// Given a visible auto-hidden scrollbar, when restarted, then only its eligible pane timer is armed.
            #[test]
            fn restarting_arms_only_visible_auto_hidden_scrollbars() {
                use soma_runtime::runtime_startup;

                use crate::test_fixtures;
                // Given
                let runtime = runtime_startup::build_current_thread().unwrap();
                let _entered = runtime.enter();
                let fixture = MuxFixture::bare();
                let mux = fixture.mux();
                let pane = test_fixtures::model_pane(mux, Size::default());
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
        use soma_platform::text_diagnostics::clean_name;

        use crate::test_fixtures::MuxFixture;

        /// Given the system hostname, when creating a pane, then its initial title uses the same bytes.
        #[test]
        fn new_pane_title_matches_the_kernel_hostname() {
            use std::fs;
            // Given
            let mut hostname = fs::read("/proc/sys/kernel/hostname").unwrap();
            assert_eq!(hostname.pop(), Some(b'\n'));
            let fixture = MuxFixture::new();
            let pane = fixture.linked_pane();
            let expected = clean_name(
                fixture
                    .mux()
                    .widths(),
                &hostname,
                false,
            )
            .unwrap();
            // When / Then
            fixture
                .mux()
                .with_registry_and_screens(|_, screens| {
                    let pane = screens
                        .get(pane)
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
            let fixture = MuxFixture::new();
            let pane = fixture.linked_pane();
            fixture
                .mux()
                .with_registry_and_screens_mut(|_, screens| {
                    let screen = screens
                        .get_mut(pane)
                        .unwrap()
                        .base_mut();
                    assert!(screen.set_title(b"existing", false));
                    // When / Then
                    assert!(!screen.set_title(b"host-\xff", false));
                    assert_eq!(screen.title(), b"existing");
                });
        }
    }
}
