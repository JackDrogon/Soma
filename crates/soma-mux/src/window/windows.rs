use std::mem;
use std::time::Duration;

use bstr::BString;
use jiff::Timestamp;
use soma_config::options::option_owner::OptionOwner;
use soma_config::options::option_store::OptionStore;
use soma_config::options::schema::OptionScope;
use soma_deadline::deadline_kind::DeadlineKind;
use soma_deadline::deadline_owner::DeadlineOwner;
use soma_emulator::pane_screens;
use soma_kernel::border::PaneBorderLines;
use soma_kernel::geometry::{Point, Rect, Size};
use soma_kernel::invalidation::Invalidation;
use soma_kernel::model_key::{LayoutNodeKey, PaneKey, WinLinkKey, WindowKey};
use soma_kernel::mux_id::WindowId;
use soma_platform::command_words::cmd_stringify_words;
use soma_platform::log::log_bytes::LogBytes;
use soma_platform::text_diagnostics::clean_name;
use soma_process::pane::pane_io::PaneIo;
use soma_process::pane::pane_process::PaneProcess;
use soma_runtime::io_resources::io_resources::IoResources;
use soma_text::c_string::c_string_bytes;
use soma_text::width::width_table::WidthTable;
use tokio::time::Instant;

use super::appearance::{PaneStatus, ScrollbarMode, ScrollbarPosition};
use super::flags::{PaneFlags, WinLinkFlags, WindowFlags};
use super::pane_close_set::PaneCloseAction;
use super::pane_records::PaneRecords;
use super::pane_records_mut::PaneRecordsMut;
use super::window::{CoordinateTarget, Direction, Window};
use super::window_close_set::WindowCloseSet;
use super::window_pending_lifecycle::{WindowLifecycleStep, WindowPendingLifecycle, WindowQueuedAction};
use super::window_registry::WindowRegistry;
use super::window_registry_mut::WindowRegistryMut;
use super::{DEFAULT_XPIXEL, DEFAULT_YPIXEL};
use crate::alerts;
use crate::layout::layout_tree::{LayoutTree, layout_floating_pane};
use crate::mux_borrow::MuxBorrow;
use crate::mux_effects::{MuxEffect, MuxEffects};
use crate::options::option_views::OptionViews;
use crate::spawn::owned_respawn_request::OwnedRespawnRequest;

/// Window data steps over live mux segments; effects run outside registry borrows.
/// Borrows data rather than retaining it. Splits tmux `window.c` operations into
/// short model commits and reentrant effects, balancing shared link references separately from pins.
#[derive(Clone, Copy)]
pub struct Windows<'a> {
    input: MuxBorrow<'a>,
}

impl<'a> Windows<'a> {
    /// Borrows live window data without acquiring model guards or ownership pins.
    pub fn new(input: MuxBorrow<'a>) -> Self {
        Self {
            input,
        }
    }

    /// Commits a link's new window and retains ownership, without releasing its previous reference.
    /// Data step of `winlink_set_window()`; the caller has already released any previous window.
    pub fn bind_link(&self, link_key: WinLinkKey, key: WindowKey) {
        self.input
            .with_registry_mut(|registry| {
                registry
                    .window_mut(key)
                    .expect("linked window disappeared")
                    .add_winlink_key(link_key);
                registry
                    .winlink_mut(link_key)
                    .expect("registered link disappeared")
                    .link_window(key);
                registry
                    .retain_window_link(key)
                    .unwrap_or_else(|_| soma_platform::fatalx!("failed to retain window link"));
            });
    }

    /// Binds a freshly allocated link without entering the releasing use case.
    /// Data step of `winlink_add()` followed by `winlink_set_window()`; a new link has no old owner.
    pub(crate) fn bind_new_link(&self, link: WinLinkKey, window: WindowKey) {
        self.input
            .with_registry(|registry| {
                let owner = registry
                    .winlink(link)
                    .expect("registered link disappeared");
                debug_assert!(
                    owner
                        .window_key()
                        .is_none()
                );
            });
        self.bind_link(link, window);
    }

    /// Removes reverse membership before the caller releases the window's link reference.
    /// Data step of `winlink_set_window()` / `winlink_remove()`; the link's forward target stays readable.
    pub fn unbind_link(&self, link: WinLinkKey, window: WindowKey) {
        self.input
            .with_registry_mut(|registry| {
                registry
                    .window_mut(window)
                    .expect("linked window disappeared")
                    .remove_winlink_key(link);
            });
    }

    /// Clears window alerts and fans the change out to every reverse link before refreshing session status.
    /// Port of `winlink_clear_flags()`; requires a registered associated link and live window.
    /// Only alert bits are cleared; visited history is preserved and only changed sessions are refreshed.
    pub fn clear_link_flags(&self, key: WinLinkKey, fx: &mut MuxEffects) {
        let input = self.input;
        // Step 1: clear window alerts and capture reverse-link order.
        let window_key = input.with_registry(|registry| {
            let link = registry
                .winlink(key)
                .expect("registered link disappeared");
            link.window_key()
                .expect("registered link has no window key")
        });
        let links = input.with_registry_mut(|registry| {
            let window = registry
                .window_mut(window_key)
                .expect("linked window disappeared");
            window.clear_alerts();
            window
                .winlinks()
                .to_vec()
        });
        // Step 2: record status invalidations only for links whose alert bits changed.
        for key in links {
            let session = input.with_registry_mut(|registry| {
                let link = registry
                    .winlink_mut(key)
                    .expect("reverse link disappeared");
                if !link
                    .flags()
                    .intersects(WinLinkFlags::ALERTS)
                {
                    return None;
                }
                link.clear_alerts();
                link.session_key()
            });
            if let Some(key) = session {
                fx.push(MuxEffect::Invalidate(Invalidation::StatusSession(key)));
            }
        }
    }

    /// Snapshot public window order before running effects that may change membership.
    pub fn keys(&self) -> smallvec::SmallVec<[WindowKey; 8]> {
        let input = self.input;
        let registry = input
            .mux()
            .borrow_registry();
        registry
            .window_keys()
            .collect()
    }

    /// Resolves the inherited border-status policy for tiled panes in this window.
    /// Port of `window_get_pane_status()`; floating-only choices are off here and option lookup re-enters the registry.
    pub fn pane_status(&self, key: WindowKey) -> PaneStatus {
        let input = self.input;
        PaneStatus::for_window(OptionViews::new(input.mux(), input.globals()), key)
    }

    /// Samples automatic-name eligibility without retaining the live window or active pane borrow.
    pub fn name_check_snapshot(input: MuxBorrow<'_>, key: WindowKey) -> Option<(WindowId, PaneKey, bool)> {
        input.with_registry(|registry| {
            let window = registry
                .window(key)
                .expect("named window must be live");
            let active = window.active_key()?;
            let pane = registry
                .pane(active)
                .expect("active pane must be live");
            Some((
                window.id(),
                active,
                pane.flags()
                    .contains(PaneFlags::CHANGED),
            ))
        })
    }

    /// Reads the remaining automatic-name debounce interval at the caller's sampled time.
    pub fn name_time_remaining(input: MuxBorrow<'_>, key: WindowKey, now: Timestamp) -> i64 {
        input.with_registry(|registry| {
            registry
                .window(key)
                .expect("named window must be live")
                .name_time_remaining(now)
        })
    }

    /// Commits a due check, disarms its timer, then consumes CHANGED before format callbacks can re-enter.
    pub fn commit_name_check(input: MuxBorrow<'_>, key: WindowKey, active: PaneKey, now: Timestamp) {
        input.with_registry_mut(|registry| {
            registry
                .window_mut(key)
                .expect("named window must be live")
                .touch_name_time(now)
        });
        input
            .deadlines()
            .disarm(DeadlineOwner::Window(key), DeadlineKind::WindowName);
        input.with_registry_mut(|registry| {
            registry
                .pane_mut(active)
                .expect("active pane must be live")
                .remove_flags(PaneFlags::CHANGED)
        });
    }

    /// Compares the expanded name with the current model name, preserving rename diagnostics.
    pub fn name_has_changed(input: MuxBorrow<'_>, key: WindowKey, id: WindowId, new_name: &[u8]) -> bool {
        input.with_registry(|registry| {
            let window = registry
                .window(key)
                .expect("named window must be live");
            if new_name == window.name() {
                soma_platform::log_debug!(
                    "@{} name not changed (still {})",
                    id.get(),
                    LogBytes::new(window.name())
                );
                return false;
            }
            soma_platform::log_debug!(
                "@{} new name {} (was {})",
                id.get(),
                LogBytes::new(new_name),
                LogBytes::new(window.name())
            );
            true
        })
    }

    /// Arms the remaining debounce interval without replacing an already queued name check.
    pub fn defer_name_check(input: MuxBorrow<'_>, key: WindowKey, id: WindowId, time_left: i64) {
        let deadline_owner = DeadlineOwner::Window(key);
        let armed = {
            let deadlines = input
                .deadlines()
                .records()
                .borrow();
            deadlines.is_armed(deadline_owner, DeadlineKind::WindowName)
        };
        if armed {
            soma_platform::log_debug!("@{} name timer already queued ({} left)", id.get(), time_left);
            return;
        }
        soma_platform::log_debug!("@{} name timer queued ({} left)", id.get(), time_left);
        let order = input.with_registry(|registry| {
            let window = registry
                .window(key)
                .expect("named window must be live");
            window
                .name_deadline_order()
                .expect("registered window has no name deadline order")
        });
        let deadline = Instant::now() + Duration::from_micros(time_left as u64);
        input
            .deadlines()
            .arm(deadline_owner, DeadlineKind::WindowName, order, deadline);
    }

    /// Derives the initial name from the active pane's command, falling back to its shell.
    /// Port of `default_window_name()` in `names.c`; a live window with no active pane returns an empty name.
    /// An active pane must have a shell when argv is empty; returned bytes are parsed into a display name.
    pub fn default_name(input: MuxBorrow<'_>, key: WindowKey) -> BString {
        let source = input.with_registry_and_pane_process(|registry, processes| {
            let window = registry
                .window(key)
                .expect("named window must be live");
            let Some(active) = window.active_key() else {
                return BString::default();
            };
            registry
                .pane(active)
                .expect("active pane must be live");
            let empty = PaneProcess::default();
            let process = processes
                .get(active)
                .map(|record| record.process())
                .unwrap_or(&empty);
            let command = cmd_stringify_words(
                input.widths(),
                process
                    .argv()
                    .iter()
                    .map(|argument| argument.as_slice()),
            );
            if command.is_empty() {
                BString::from(
                    process
                        .shell()
                        .expect("active pane has a shell"),
                )
            } else {
                command
            }
        });
        parse_window_name(input.widths(), &source)
    }

    /// Data step of `window_resize()`: maps zero pixels to defaults, logs and commits cell dimensions.
    /// Returns normalized pixel updates for the caller to commit after clipping and redrawing its menu.
    pub fn commit_size(
        &self,
        key: WindowKey,
        size: Size,
        horizontal_pixels: Option<u32>,
        vertical_pixels: Option<u32>,
    ) -> (Option<u32>, Option<u32>) {
        let horizontal_pixels =
            horizontal_pixels.map(|pixels| if pixels == 0 { DEFAULT_XPIXEL as u32 } else { pixels });
        let vertical_pixels =
            vertical_pixels.map(|pixels| if pixels == 0 { DEFAULT_YPIXEL as u32 } else { pixels });
        self.input
            .with_registry_mut(|registry| {
                let window = registry
                    .window_mut(key)
                    .expect("resized window disappeared");
                soma_platform::log_debug!(
                    "window_resize: @{} resize {}x{} ({}x{})",
                    window
                        .id()
                        .get(),
                    size.width,
                    size.height,
                    horizontal_pixels.unwrap_or(
                        window
                            .pixels()
                            .width
                    ),
                    vertical_pixels.unwrap_or(
                        window
                            .pixels()
                            .height
                    )
                );
                window.set_size(size);
            });
        (horizontal_pixels, vertical_pixels)
    }

    /// Data tail of `window_resize()`: commits normalized pixel updates before invalidating the scene.
    /// The server has already clipped and requested redraw of any installed menu.
    pub fn commit_pixels(&self, key: WindowKey, horizontal_pixels: Option<u32>, vertical_pixels: Option<u32>) {
        self.input
            .with_registry_mut(|registry| {
                let window = registry
                    .window_mut(key)
                    .expect("resized window disappeared");
                let mut pixels = window.pixels();
                if let Some(width) = horizontal_pixels {
                    pixels.width = width;
                }
                if let Some(height) = vertical_pixels {
                    pixels.height = height;
                }
                window.set_pixels(pixels);
                window.bump_redraw_scene_generation();
            });
    }

    /// Pins a window until the caller releases its temporary ownership.
    /// Port of the temporary-reference use of `window_add_ref()`; requires a live window and must
    /// pair with `release_window`. Counts do not alter session link membership; `source` is diagnostic only.
    pub fn retain_window(&self, key: WindowKey, source: &[u8]) {
        let input = self.input;
        let (id, references) = {
            let mut registry = input
                .mux()
                .registry()
                .borrow_mut();
            registry
                .pin_window(key)
                .expect("failed to pin window");
            let window = registry
                .window(key)
                .expect("pinned window disappeared");
            (window.id(), WindowRegistry::new(&registry).window_references(key))
        };
        soma_platform::log_debug!("window_add_ref: @{} {}, now {}", id.get(), LogBytes::new(source), references);
    }

    /// Samples public identity and total link/pin ownership at a `window_remove_ref()` boundary.
    pub fn reference_state(&self, key: WindowKey) -> (WindowId, usize) {
        self.input
            .with_registry(|registry| {
                let window = registry
                    .window(key)
                    .expect("released window disappeared");
                (
                    window.id(),
                    registry
                        .window_registry()
                        .window_references(key),
                )
            })
    }

    /// Commits activity before queuing the activity alert.
    /// Port of `window_update_activity()`; requires a live window and queues alerts after ending the model borrow.
    pub fn update_activity(&self, key: WindowKey) {
        self.input
            .with_registry_mut(|registry| {
                registry
                    .window_mut(key)
                    .expect("activity window disappeared")
                    .touch_activity();
            });
        alerts::Alerts::new(self.input).queue(key, alerts::AlertFlags::ACTIVITY);
    }

    /// Commits the already cleaned name and returns the previous bytes before any rename notification.
    /// Data step of `window_set_name()`; the window must be live.
    pub fn commit_name(&self, key: WindowKey, name: BString) -> BString {
        self.input
            .with_registry_mut(|registry| {
                registry
                    .window_mut(key)
                    .expect("renamed window disappeared")
                    .rename(name)
            })
    }

    /// Whether a respawn must first close this window's endpoints or pending lifecycle.
    pub fn respawn_needs_close(&self, key: WindowKey) -> bool {
        self.input
            .with_registry_and_pane_process(|registry, processes| {
                PaneRecords::new(registry).window_respawn_needs_close(key, processes)
            })
    }

    /// Pins the first respawn request and queues later requests behind the existing close barrier.
    /// Requires a live window and a prepared owned request with deferred command completion.
    /// One lifecycle pin spans the entire FIFO and is released only when owner state clears.
    pub fn request_respawn(&self, key: WindowKey, request: OwnedRespawnRequest) {
        let already_pending = self
            .input
            .with_registry(|registry| {
                let window = registry
                    .window(key)
                    .expect("respawn window disappeared");
                window
                    .pending_lifecycle()
                    .is_some()
            });
        if !already_pending {
            self.retain_window(key, b"window lifecycle");
        }
        self.input
            .with_registry_mut(|registry| {
                let window = registry
                    .window_mut(key)
                    .expect("respawn window disappeared");
                if let Some(pending) = window
                    .pending_lifecycle_mut()
                    .as_mut()
                {
                    pending.enqueue(WindowQueuedAction::Respawn(request));
                    return;
                }
                window.start_pending_lifecycle(WindowPendingLifecycle::new(key, Some(request)));
            });
    }

    /// Steps an eligible window respawn barrier after independent pane lifecycles finish.
    /// Missing/ineligible work returns `None`; unfinished or failed closure restores the barrier.
    /// Successful closure releases endpoint fields and hands back the respawn request; the caller
    /// commits it before advancing the window FIFO with `next_window_lifecycle_action`.
    pub fn step_window_respawn(
        &self,
        key: WindowKey,
        resources: &mut IoResources,
    ) -> Option<OwnedRespawnRequest> {
        let input = self.input;
        let mut close = input.with_registry_and_pane_process_mut(|registry, processes| {
            PaneRecordsMut::new(registry).take_window_respawn_close(key, processes)
        })?;
        let step = close.step(
            self.input
                .mux(),
            self.input
                .process(),
            resources,
        );
        if !matches!(step, Ok(())) {
            input.with_registry_mut(|registry| {
                let window = registry
                    .window_mut(key)
                    .expect("closing window disappeared");
                let pending = window
                    .pending_lifecycle_mut()
                    .as_mut()
                    .expect("closing window lifecycle disappeared");
                pending.restore_close(close);
            });
            return None;
        }
        let request = input.with_registry_mut(|registry| {
            let window = registry
                .window_mut(key)
                .expect("respawn window disappeared");
            let pending = window
                .pending_lifecycle_mut()
                .as_mut()
                .expect("window lifecycle disappeared");
            pending.take_respawn()
        });
        self.finish_window_close_set(close);
        Some(request)
    }

    /// Advances the window FIFO by exactly one action, so each continuation runs before the next.
    /// A pane action moves into its live pane's FIFO or comes back unqueued when the pane vanished;
    /// a later window respawn starts a fresh barrier; exhaustion clears owner state for the caller to unpin.
    pub fn next_window_lifecycle_action(&self, key: WindowKey) -> WindowLifecycleStep {
        let input = self.input;
        // Step 1: transfer only the FIFO head out of the owner borrow.
        let next = input.with_registry_mut(|registry| {
            let window = registry.window_mut(key)?;
            let pending = window
                .pending_lifecycle_mut()
                .as_mut()?;
            pending.next_action()
        });
        // Step 2: a new respawn keeps the pin; pane actions continue into their own FIFOs.
        match next {
            Some(WindowQueuedAction::Respawn(request)) => {
                input.with_registry_mut(|registry| {
                    let window = registry
                        .window_mut(key)
                        .expect("lifecycle window disappeared");
                    let pending = window
                        .pending_lifecycle_mut()
                        .as_mut()
                        .expect("window lifecycle disappeared while advancing");
                    pending.begin_respawn(request);
                });
                WindowLifecycleStep::RespawnStarted
            }
            Some(WindowQueuedAction::Pane {
                pane,
                action,
            }) => match self.forward_window_pane_action(pane, action) {
                Some(action) => WindowLifecycleStep::Unqueued(action),
                None => WindowLifecycleStep::Forwarded,
            },
            None => {
                // Step 3: only exhaustion clears owner state; the caller releases the lifecycle pin.
                self.clear_window_lifecycle(key);
                WindowLifecycleStep::Cleared
            }
        }
    }

    /// Transfers an action to a live pane, or returns it when that pane has vanished.
    fn forward_window_pane_action(&self, key: PaneKey, action: PaneCloseAction) -> Option<PaneCloseAction> {
        self.input
            .with_registry_and_pane_process_mut(|registry, processes| {
                let Some(pane) = registry.pane_mut(key) else {
                    return Some(action);
                };
                let empty = PaneIo::default();
                let pane_io = processes
                    .get(pane.model_key())
                    .map_or(&empty, |record| record.io());
                pane.enqueue_lifecycle(pane_io, action);
                None
            })
    }

    /// Detaches exhausted lifecycle state outside the model borrow, without releasing its window pin.
    /// The command caller releases that pin after consuming `Cleared`.
    fn clear_window_lifecycle(&self, key: WindowKey) {
        let pending = self
            .input
            .with_registry_mut(|registry| {
                registry
                    .window_mut(key)
                    .expect("lifecycle window disappeared")
                    .pending_lifecycle_mut()
                    .take()
            });
        drop(pending);
    }

    /// Releases retired endpoint fields in captured pane order after the combined barrier succeeds.
    /// Removed pane keys are skipped; each present pane's endpoint owners are dropped outside registry borrows.
    pub(super) fn finish_window_close_set(&self, close: WindowCloseSet) {
        let input = self.input;
        for owner in close.into_owners() {
            if input.with_registry(|registry| {
                registry
                    .pane(owner.pane())
                    .is_some()
            }) {
                super::panes::Panes::finish_pane_close_set(input, owner);
            }
        }
    }

    /// Port of `window_create()`: registers an empty window with inherited-option policy and identity.
    /// Cell size and per-cell pixels are initialized before registration; zero pixel axes use defaults.
    /// The caller registers its UI companion before finishing activity; no panes or references are added here.
    pub fn register_window(&self, width: u32, height: u32, xpixel: u32, ypixel: u32) -> WindowKey {
        let input = self.input;
        // Step 1: allocate timer ranks before sampling inherited window options.
        let orders = (
            input
                .deadlines()
                .new_deadline_order(),
            input
                .deadlines()
                .new_deadline_order(),
            input
                .deadlines()
                .new_deadline_order(),
        );
        let options = OptionViews::new(input.mux(), input.globals());
        let owner = OptionOwner::GlobalWindow;
        let scrollbar = ScrollbarMode::from_option(
            options
                .at(owner)
                .number(b"pane-scrollbars"),
        );
        let scrollbar_position = ScrollbarPosition::from_option(
            options
                .at(owner)
                .number(b"pane-scrollbars-position"),
        );
        let window = Window::create(
            Size {
                width,
                height,
            },
            Size {
                width: xpixel,
                height: ypixel,
            },
            orders,
            Box::new(OptionStore::new(Some(OptionScope::WINDOW))),
            (scrollbar, scrollbar_position),
        );
        // Step 2: bind identity and publish the window before companion registration.
        input.with_registry_mut(|registry| WindowRegistryMut::new(registry).create_window(window))
    }

    /// Port of `window_create()`: finishes activity/logging after the caller registers the UI companion.
    pub fn finish_window_creation(&self, key: WindowKey) {
        self.update_activity(key);
        self.input
            .with_registry(|registry| {
                let window = registry
                    .window(key)
                    .expect("new window disappeared");
                soma_platform::log_debug!(
                    "window_create: @{} create {}x{} ({}x{})",
                    window
                        .id()
                        .get(),
                    window
                        .size()
                        .width,
                    window
                        .size()
                        .height,
                    window
                        .pixels()
                        .width,
                    window
                        .pixels()
                        .height
                );
            });
    }

    /// Port of `window_destroy()`: takes storage only after all retained panes and references are gone.
    /// Live windows or parents with retained panes are left intact; invalid keys/counts are fatal invariants.
    /// The caller retires UI and drops the returned owner after the registry borrow ends.
    pub fn reclaim_window_storage(&self, key: WindowKey) -> Option<Window> {
        let removed = self
            .input
            .with_registry_mut(|registry| registry.take_destroyed_window_if_orphaned(key));
        match removed {
            Ok(owner) => owner,
            Err(_) => soma_platform::fatalx!("failed to remove window root"),
        }
    }

    /// Redraws incoming and outgoing active styles while keeping a selected floating pane foremost.
    /// Port of `window_redraw_active_switch()`; requires registered related owners. An unchanged
    /// selection or a conflicting modal pane does nothing; moving a float invalidates the scene.
    pub fn redraw_active_switch(&self, window_key: WindowKey, key: PaneKey) {
        let input = self.input;
        let selection = input.with_registry(|registry| {
            let window = registry
                .window_storage(window_key)
                .expect("incoming pane window disappeared");
            let pane = registry
                .pane(key)
                .expect("incoming pane disappeared");
            let active = window.active_key();
            if window
                .modal_key()
                .is_some_and(|modal| modal != key)
                || active == Some(key)
            {
                return None;
            }
            Some((active, pane.is_floating(window.layout())))
        });
        let Some((active, floating)) = selection else { return };
        let styles = self
            .input
            .screens()
            .window_styles(key);
        input.with_registry_and_screens_mut(|registry, screens| {
            registry
                .pane_mut(key)
                .expect("incoming pane disappeared")
                .redraw_active_style(
                    screens
                        .get_mut(key)
                        .expect("incoming pane screens disappeared"),
                    styles,
                )
        });
        if floating {
            input.with_registry_mut(|registry| {
                registry
                    .window_mut(window_key)
                    .expect("incoming pane window disappeared")
                    .move_pane_in_z_order(key, 0);
            });
            input
                .screens()
                .insert_flags(key, pane_screens::ScreenFlags::REDRAW);
            input.with_registry_mut(|registry| {
                let window = registry
                    .window_mut(window_key)
                    .expect("incoming pane window disappeared");
                window.bump_redraw_scene_generation();
            });
        }
        if let Some(active) = active {
            let styles = self
                .input
                .screens()
                .window_styles(active);
            input.with_registry_and_screens_mut(|registry, screens| {
                registry
                    .pane_mut(active)
                    .expect("active pane disappeared")
                    .redraw_active_style(
                        screens
                            .get_mut(active)
                            .expect("active pane screens disappeared"),
                        styles,
                    )
            });
        }
    }

    /// Damages the old and new floating areas, including borders and reserved scrollbar columns.
    /// Port of `server_redraw_floating_pane()`; the caller flushes after both damage entries are committed.
    pub fn redraw_floating_pane(&self, key: PaneKey, old: Rect<i32>, fx: &mut MuxEffects) {
        let input = self.input;
        // Step 1: use the current scrollbar reservation for both old and new areas.
        let (window_key, new, scrollbar_left, scrollbar_right) = input.with_registry(|registry| {
            let pane = registry
                .pane(key)
                .expect("floating pane is registered");
            let window_key = pane
                .window_key()
                .expect("floating pane has a window");
            let window = registry
                .window_storage(window_key)
                .expect("floating window is registered");
            let width = pane.reserved_scrollbar_width(
                window,
                pane.scrollbar_modes(registry, window)
                    .active_hides,
                input
                    .screens()
                    .is_alternate(key),
            );
            let (left, right) = if window
                .scrollbar()
                .1
                == ScrollbarPosition::Left
            {
                (width, 0)
            } else {
                (0, width)
            };
            (
                window_key,
                Rect {
                    origin: pane.position(),
                    size: pane.size(),
                },
                left,
                right,
            )
        });
        // Step 2: damage the vacated area before the destination, including borders and scrollbars.
        input.with_registry_mut(|registry| {
            let window = registry
                .window_mut(window_key)
                .expect("floating window is registered");
            for area in [old, new] {
                if let Some(damage) = floating_damage_area(area, scrollbar_left, scrollbar_right) {
                    window.damage_area(damage);
                }
            }
        });
        // Step 3: refresh status after both damage entries are queued.
        fx.push(MuxEffect::Invalidate(Invalidation::StatusWindow(window_key)));
    }

    /// Data step of `window_lost_pane()`: clears a matching mux mark and repairs history, modal state and the
    /// active pane from precomputed neighbour keys. Returns the replacement active pane, if the lost pane was
    /// active; the caller announces and focuses it, then invalidates the scene.
    /// # Panics
    /// The window and pane must be registered and related.
    pub fn commit_lost_pane(
        &self,
        window_key: WindowKey,
        pane_key: PaneKey,
        previous_key: Option<PaneKey>,
        next_key: Option<PaneKey>,
    ) -> Option<PaneKey> {
        let input = self.input;
        input.with_registry(|registry| {
            let window = registry
                .window_storage(window_key)
                .expect("lost pane window disappeared");
            let pane = registry
                .pane(pane_key)
                .expect("lost pane disappeared");
            soma_platform::log_debug!(
                "window_lost_pane: @{} pane %{}",
                window
                    .id()
                    .get(),
                pane.id()
                    .get()
            );
        });
        if input
            .mux()
            .marked()
            .pane_key()
            == Some(pane_key)
        {
            input
                .mux()
                .clear_marked();
        }
        input.with_registry_mut(|registry| {
            PaneRecordsMut::new(registry).lose_pane(window_key, pane_key, previous_key, next_key)
        })
    }

    /// Admission step of `window_set_active_pane()`: `None` for an unchanged or modal-blocked selection,
    /// otherwise whether the pane is hidden by zoom and the window must be unzoomed before the commit.
    /// # Panics
    /// The window and pane must be registered and related.
    pub fn admit_active_pane(&self, window_key: WindowKey, pane_key: PaneKey) -> Option<bool> {
        self.input
            .with_registry(|registry| {
                let window = registry
                    .window(window_key)
                    .expect("selected window disappeared");
                let pane = registry
                    .pane(pane_key)
                    .expect("selected pane disappeared");
                soma_platform::log_debug!(
                    "window_set_active_pane: pane %{}",
                    pane.id()
                        .get()
                );
                window
                    .allows_selection(pane_key)
                    .then_some(
                        window
                            .flags()
                            .contains(WindowFlags::ZOOMED)
                            && !pane.is_visible(window),
                    )
            })
    }

    /// Commit step of `window_set_active_pane()`: moves the pane to the front of the window's history, pushes
    /// the previous active pane and makes the pane active. Returns the previous active pane.
    /// # Panics
    /// The window must be registered.
    pub fn commit_active_pane(&self, window_key: WindowKey, pane_key: PaneKey) -> Option<PaneKey> {
        self.input
            .with_registry_mut(|registry| {
                let window = registry
                    .window_mut(window_key)
                    .expect("selected window disappeared");
                let previous_key = window.active_key();
                let mut history = mem::take(window.last_panes_mut());
                let mut windows = WindowRegistryMut::new(registry);
                windows.remove_pane_from_history(&mut history, pane_key);
                if let Some(previous) = previous_key {
                    windows.push_pane_history(&mut history, previous);
                }
                windows.commit_active_pane(window_key, pane_key, history);
                previous_key
            })
    }

    /// Target step of `window_zoom()`: `None` when the pane's window is already zoomed or has one pane,
    /// otherwise the window and whether the pane must be selected first (it is not active and no active
    /// float stays above the zoom).
    /// # Panics
    /// The pane must be registered with a live window.
    pub fn zoom_target(&self, pane_key: PaneKey) -> Option<(WindowKey, bool)> {
        self.input
            .with_registry(|registry| {
                let pane = registry
                    .pane(pane_key)
                    .expect("zoom pane disappeared");
                let window_key = pane
                    .window_key()
                    .expect("zoom pane has no window");
                let window = registry
                    .window(window_key)
                    .expect("zoom window disappeared");
                if window
                    .flags()
                    .contains(WindowFlags::ZOOMED)
                    || window
                        .pane_keys()
                        .count()
                        == 1
                {
                    return None;
                }
                let active = window.active_key();
                let active_allows_zoom = active.is_some_and(|key| {
                    registry
                        .pane(key)
                        .expect("active pane disappeared")
                        .floats_over_zoom(window.layout())
                });
                Some((window_key, active != Some(pane_key) && !active_allows_zoom))
            })
    }

    /// Step of `window_zoom()`: marks the target zoomed and saves the shared root and every pane's cell
    /// before the temporary zoom layout replaces them. Returns the window's panes in stored order.
    /// # Panics
    /// The window and its ordered panes must be registered.
    pub fn save_zoom_layout(&self, window_key: WindowKey, pane_key: PaneKey) -> Vec<PaneKey> {
        self.input
            .with_registry_mut(|registry| {
                registry
                    .pane_mut(pane_key)
                    .expect("zoom pane disappeared")
                    .insert_flags(PaneFlags::ZOOMED);
                let window = registry
                    .window_mut(window_key)
                    .expect("zoom window disappeared");
                window.set_saved_layout_root(window.layout_root());
                let panes = window
                    .pane_keys()
                    .collect::<Vec<_>>();
                for &key in &panes {
                    registry
                        .pane_mut(key)
                        .expect("ordered pane disappeared")
                        .save_layout_cell();
                }
                panes
            })
    }

    /// Overlay step of `window_zoom()`: recreates one float kept above the zoom, after the target's zoom cell,
    /// with its saved geometry and without consuming its original cell. Returns the new unassigned cell, or
    /// `None` for the target itself and panes that are not floats over the zoom; the caller assigns it.
    /// # Panics
    /// The window, the target with its zoom cell and the overlay pane must be registered.
    pub fn create_zoom_overlay_cell(
        &self,
        window_key: WindowKey,
        pane_key: PaneKey,
        overlay: PaneKey,
    ) -> Option<LayoutNodeKey> {
        let input = self.input;
        let geometry = input.with_registry(|registry| {
            let pane = registry
                .pane(overlay)
                .expect("ordered pane disappeared");
            let window = registry
                .window_storage(window_key)
                .expect("zoom window disappeared");
            let saved = pane.saved_layout_cell()?;
            if overlay == pane_key
                || !pane
                    .flags()
                    .contains(PaneFlags::FLOATOVERZOOM)
                || !window
                    .layout()
                    .is_floating(saved)
            {
                return None;
            }
            Some(
                window
                    .layout()
                    .geometry(saved),
            )
        })?;
        let cell = input.with_registry_mut(|registry| {
            let anchor = registry
                .pane(pane_key)
                .expect("zoom pane disappeared")
                .layout_cell();
            let window = registry
                .window_mut(window_key)
                .expect("zoom window disappeared");
            layout_floating_pane(window, anchor, geometry)
        });
        Some(cell)
    }

    /// Step of `window_zoom()`: a formerly floating target is now tiled and must sit behind the retained floats.
    /// # Panics
    /// The window and the target with its saved cell must be registered.
    pub fn lower_floating_zoom_target(&self, window_key: WindowKey, pane_key: PaneKey) {
        let input = self.input;
        let move_back = input.with_registry(|registry| {
            let window = registry
                .window_storage(window_key)
                .expect("zoom window disappeared");
            let pane = registry
                .pane(pane_key)
                .expect("zoom pane disappeared");
            let saved = pane
                .saved_layout_cell()
                .expect("zoomed pane must have a saved cell");
            window
                .layout()
                .is_floating(saved)
        });
        if !move_back {
            return;
        }
        input.with_registry_mut(|registry| {
            let window = registry
                .window_mut(window_key)
                .expect("zoom window disappeared");
            let back = window
                .z_order_keys()
                .count()
                - 1;
            window.move_pane_in_z_order(pane_key, back);
        });
    }

    /// Whether a live window is zoomed; `window_unzoom()` does nothing otherwise.
    /// # Panics
    /// The window must be live.
    pub fn is_zoomed(&self, window_key: WindowKey) -> bool {
        self.input
            .with_registry(|registry| {
                let window = registry
                    .window(window_key)
                    .expect("zoom window disappeared");
                window
                    .flags()
                    .contains(WindowFlags::ZOOMED)
            })
    }

    /// Commits the zoom flag of `window_zoom()` / `window_unzoom()`, before their notices.
    /// # Panics
    /// The window must be live.
    pub fn set_zoomed(&self, window_key: WindowKey, zoomed: bool) {
        self.input
            .with_registry_mut(|registry| {
                registry
                    .window_mut(window_key)
                    .expect("zoom window disappeared")
                    .set_zoomed(zoomed);
            });
    }

    /// Step of `window_unzoom()`: copies overlay edits back to saved cells before the temporary layout is
    /// discarded. Returns the window's panes in stored order and the zoomed target, if any.
    /// # Panics
    /// The window and its ordered panes must be registered.
    pub fn save_zoom_overlay_geometry(&self, window_key: WindowKey) -> (Vec<PaneKey>, Option<PaneKey>) {
        self.input
            .with_registry_mut(|registry| {
                let window = registry
                    .window_storage(window_key)
                    .expect("zoom window disappeared");
                let panes = window
                    .pane_keys()
                    .collect::<Vec<_>>();
                let mut zoomed = None;
                for &key in &panes {
                    let pane = registry
                        .pane(key)
                        .expect("ordered pane disappeared");
                    if pane
                        .flags()
                        .contains(PaneFlags::ZOOMED)
                    {
                        zoomed = Some(key);
                        continue;
                    }
                    if !pane
                        .flags()
                        .contains(PaneFlags::FLOATOVERZOOM)
                    {
                        continue;
                    }
                    let (Some(saved), Some(current)) = (pane.saved_layout_cell(), pane.layout_cell()) else {
                        continue;
                    };
                    let window = registry
                        .window_mut(window_key)
                        .expect("zoom window disappeared");
                    let geometry = window
                        .layout()
                        .geometry(current);
                    let floating_geometry = window
                        .layout()
                        .floating_geometry(current);
                    window
                        .layout_mut()
                        .set_geometry(saved, geometry);
                    window
                        .layout_mut()
                        .set_floating_geometry(saved, floating_geometry);
                }
                (panes, zoomed)
            })
    }

    /// Step of `window_unzoom()`: releases the temporary tree before restoring the original root and consuming
    /// every saved cell of `panes`.
    /// # Panics
    /// The window and `panes` must be registered.
    pub fn restore_zoom_layout(&self, window_key: WindowKey, panes: &[PaneKey]) {
        let input = self.input;
        let detached_panes = input.with_registry_mut(|registry| {
            registry
                .window_mut(window_key)
                .expect("zoom window disappeared")
                .remove_layout(false)
        });
        LayoutTree::clear_pane_cells(input, &detached_panes);
        input.with_registry_mut(|registry| {
            let window = registry
                .window_mut(window_key)
                .expect("zoom window disappeared");
            window.restore_zoom_layout_root();
            for &key in panes {
                registry
                    .pane_mut(key)
                    .expect("ordered pane disappeared")
                    .restore_layout_cell();
            }
        });
    }

    /// Step of `window_unzoom()`: returns a floating target to the floating band, foremost only when it remains
    /// active.
    /// # Panics
    /// The window and target must be registered.
    pub fn restore_floating_zoom_stacking(&self, window_key: WindowKey, zoomed: PaneKey) {
        let input = self.input;
        let (floating, active) = input.with_registry(|registry| {
            let window = registry
                .window_storage(window_key)
                .expect("zoom window disappeared");
            let pane = registry
                .pane(zoomed)
                .expect("zoom pane disappeared");
            (pane.is_floating(window.layout()), window.active_key() == Some(zoomed))
        });
        if !floating {
            return;
        }
        input.with_registry_mut(|registry| {
            if active {
                registry
                    .window_mut(window_key)
                    .expect("zoom window disappeared")
                    .move_pane_in_z_order(zoomed, 0);
            } else {
                WindowRegistryMut::new(registry).move_floating_pane_back(window_key, zoomed);
            }
        });
    }

    /// Returns the pane whose layout is saved by the current zoom.
    /// Port of `window_zoomed_pane()`; requires retained window storage and returns `None` without a tiled zoom cell.
    pub fn zoomed_pane(&self, key: WindowKey) -> Option<PaneKey> {
        self.input
            .with_registry(|registry| {
                registry
                    .window_storage(key)
                    .expect("zoom window disappeared")
                    .zoomed_pane(registry)
            })
    }

    /// Whether the active pane is a floating overlay above the current zoom.
    /// Port of `window_active_pane_is_over_zoom()`; requires retained window storage, without changing selection.
    pub fn active_pane_is_over_zoom(&self, key: WindowKey) -> bool {
        self.input
            .with_registry(|registry| {
                registry
                    .window_storage(key)
                    .expect("zoom window disappeared")
                    .active_pane_is_over_zoom(registry)
            })
    }

    /// Record step of `window_push_zoom()`: keeps the current zoom target as restoration intent only when
    /// `flag` is set and `always` or the current zoom permits it, otherwise clears it. The caller then unzooms.
    /// # Panics
    /// The window must be live.
    pub fn record_zoom_target(&self, window_key: WindowKey, always: bool, flag: bool) {
        self.input
            .with_registry_mut(|registry| {
                let window = registry
                    .window(window_key)
                    .expect("zoom window disappeared");
                let target = window.zoomed_pane(registry);
                soma_platform::log_debug!(
                    "window_push_zoom: @{} {}",
                    window
                        .id()
                        .get(),
                    i32::from(
                        flag && window
                            .flags()
                            .contains(WindowFlags::ZOOMED)
                    )
                );
                registry
                    .window_mut(window_key)
                    .expect("zoom window disappeared")
                    .push_zoom_target(always, flag, target);
            });
    }

    /// Choice step of `window_pop_zoom()`: consumes the live window's restoration intent and returns the pane
    /// to zoom, preferring a selected non-overlay pane, then the saved target if still present, then the
    /// active pane. `None` without saved intent or any such pane.
    /// # Panics
    /// The window and its active pane must be live.
    pub fn take_zoom_target(&self, window_key: WindowKey) -> Option<PaneKey> {
        self.input
            .with_registry_mut(|registry| {
                let window = registry
                    .window(window_key)
                    .expect("zoom window disappeared");
                soma_platform::log_debug!(
                    "window_pop_zoom: @{} {}",
                    window
                        .id()
                        .get(),
                    i32::from(
                        window
                            .flags()
                            .contains(WindowFlags::WASZOOMED)
                    )
                );
                if !window
                    .flags()
                    .contains(WindowFlags::WASZOOMED)
                {
                    return None;
                }
                let mut target = window.was_zoomed_key();
                if let Some(active) = window.active_key() {
                    let pane = registry
                        .pane(active)
                        .expect("active pane disappeared");
                    if !pane.floats_over_zoom(window.layout()) {
                        target = Some(active);
                    }
                }
                if target.is_none_or(|key| {
                    !window.has_pane(key)
                        || registry
                            .pane(key)
                            .is_none()
                }) {
                    target = window.active_key();
                }
                let window = registry
                    .window_mut(window_key)
                    .expect("zoom window disappeared");
                window.clear_was_zoomed_flag();
                window.clear_was_zoomed();
                target
            })
    }

    /// Neighbour step of `window_remove_pane()`: the panes before and after a member in its window's order,
    /// which `window_lost_pane()` uses to pick a replacement.
    /// # Panics
    /// The pane must be registered with a live parent.
    pub fn ordered_neighbours(&self, key: PaneKey) -> (Option<PaneKey>, Option<PaneKey>) {
        self.input
            .with_registry(|registry| {
                let pane = registry
                    .pane(key)
                    .expect("removed pane disappeared");
                let parent = pane
                    .window_key()
                    .expect("removed pane has no window");
                let window = registry
                    .window_storage(parent)
                    .expect("pane parent disappeared");
                (
                    window.ordered_pane_neighbor(window.panes(), key, false),
                    window.ordered_pane_neighbor(window.panes(), key, true),
                )
            })
    }

    /// Order step of `window_remove_pane()`: removes the member from the window's index and stacking order and
    /// invalidates the scene, before the caller starts the pane's teardown.
    /// # Panics
    /// The window must be live.
    pub fn remove_pane_order(&self, window_key: WindowKey, key: PaneKey) {
        self.input
            .with_registry_mut(|registry| {
                let window = registry
                    .window_mut(window_key)
                    .expect("removed pane window disappeared");
                window.remove_pane_order(key);
                window.bump_redraw_scene_generation();
            });
    }

    /// Clears history before sampling the pane order for `window_destroy_panes()`.
    /// Membership stays intact until each pane's caller begins teardown.
    pub fn take_destroyed_panes(&self, key: WindowKey) -> Vec<PaneKey> {
        let input = self.input;
        // Step 1: history must be empty before any pane teardown can re-enter.
        input.with_registry_mut(|registry| {
            let window = registry
                .window_mut(key)
                .expect("window disappeared");
            window
                .last_panes_mut()
                .clear();
        });
        // Step 2: snapshot index order, leaving membership visible until each pane is destroyed.
        input.with_registry(|registry| {
            let window = registry
                .window(key)
                .expect("window disappeared");
            window
                .pane_keys()
                .collect::<Vec<_>>()
        })
    }

    /// Discards zoom state and public identity without callbacks in `window_destroy()` order.
    /// Requires a live window with no pending lifecycle and released ownership.
    pub fn prepare_destroy(&self, key: WindowKey) {
        let input = self.input;
        // Step 1: lifecycle ownership must have ended before destruction begins.
        let (id, references) = input.with_registry(|registry| {
            let references = WindowRegistry::new(registry).window_references(key);
            let window = registry
                .window(key)
                .expect("destroyed window disappeared");
            if window
                .pending_lifecycle()
                .is_some()
            {
                soma_platform::fatalx!("destroying window with pending lifecycle");
            }
            (window.id(), references)
        });
        soma_platform::log_debug!("window @{} destroyed ({} references)", id.get(), references);
        // Step 2: discard zoom snapshots; restoring geometry would publish notifications and re-enter teardown.
        input.with_registry_mut(|registry| {
            let window = registry
                .window_mut(key)
                .expect("destroyed window disappeared");
            if !window
                .flags()
                .contains(WindowFlags::ZOOMED)
            {
                return;
            }
            window.set_zoomed(false);
            let panes = window
                .pane_keys()
                .collect::<Vec<_>>();
            for key in panes {
                let pane = registry
                    .pane_mut(key)
                    .expect("ordered pane disappeared");
                pane.remove_flags(PaneFlags::ZOOMED);
                pane.set_saved_layout_cell(None);
            }
        });
        // Step 3: remove public identity before layout and menu cleanup.
        input.with_registry_mut(|registry| registry.detach_window_index(key));
    }

    /// Clears active then saved layout before menu cancellation and pane destruction.
    /// Data step of `window_destroy()`; no pane geometry restoration or notifications run here.
    pub fn clear_destroyed_layout(&self, key: WindowKey) {
        let input = self.input;
        // Step 1: clear the active tree and its pane cells before touching the saved tree.
        let detached_panes = input.with_registry_mut(|registry| {
            registry
                .window_mut(key)
                .expect("destroyed window disappeared")
                .remove_layout(false)
        });
        LayoutTree::clear_pane_cells(input, &detached_panes);
        // Step 2: discard the saved tree without restoring geometry or running callbacks.
        input.with_registry_mut(|registry| {
            let window = registry
                .window_mut(key)
                .expect("destroyed window disappeared");
            if let Some(saved_root) = window.saved_layout_root() {
                let mut detached_panes = Vec::with_capacity(
                    window
                        .panes()
                        .len(),
                );
                window
                    .layout_mut()
                    .remove_subtree(saved_root, false, &mut detached_panes);
                window.set_saved_layout_root(None);
            }
        });
    }

    /// Resolves tmux's named coordinate targets before applying modal and z-order hit testing.
    /// Port of `window_find_string()`; matches ASCII case-insensitively up to NUL. Unknown names
    /// or coordinates with no hit return `None`; recognized names require retained window storage.
    pub fn find_string(&self, window: WindowKey, value: &[u8]) -> Option<PaneKey> {
        const TARGETS: [(&[u8], CoordinateTarget); 8] = [
            (b"top".as_slice(), CoordinateTarget::Top),
            (b"bottom".as_slice(), CoordinateTarget::Bottom),
            (b"left".as_slice(), CoordinateTarget::Left),
            (b"right".as_slice(), CoordinateTarget::Right),
            (b"top-left".as_slice(), CoordinateTarget::TopLeft),
            (b"top-right".as_slice(), CoordinateTarget::TopRight),
            (b"bottom-left".as_slice(), CoordinateTarget::BottomLeft),
            (b"bottom-right".as_slice(), CoordinateTarget::BottomRight),
        ];
        let value = c_string_bytes(value);
        let (_, target) = TARGETS
            .iter()
            .find(|(name, _)| value.eq_ignore_ascii_case(name))?;
        let status = self.pane_status(window);
        let (x, y) = self
            .input
            .with_registry(|registry| {
                registry
                    .window_storage(window)
                    .expect("target window is live")
                    .target_coordinates(*target, status)
            });
        self.pane_at(window, x, y)
    }

    /// Inherited option reads run outside the registry; modal panes and z-order retain hit-test priority.
    /// Port of `window_get_active_at()`; requires retained window storage and registered ordered panes.
    /// A modal pane is the only possible hit; otherwise floats precede tiled top-status rows and stacking-order
    /// geometry tests. Returns `None` if no visible pane contains the coordinates.
    pub fn pane_at(&self, window: WindowKey, x: u32, y: u32) -> Option<PaneKey> {
        let input = self.input;
        let status = self.pane_status(window);
        let (modal, panes, active_hides) = input.with_registry(|registry| {
            let window = registry
                .window_storage(window)
                .expect("selected window disappeared");
            let panes: smallvec::SmallVec<[PaneKey; 8]> = window
                .z_order_keys()
                .collect();
            let active_hides = window
                .active_key()
                .is_some_and(|active| {
                    let pane = registry
                        .pane(active)
                        .expect("active pane disappeared");
                    pane.scrollbar_mode()
                        .hides
                });
            (window.modal_key(), panes, active_hides)
        });
        if let Some(modal) = modal {
            return self
                .pane_contains_with_scrollbar(modal, x, y, false, Some(active_hides))
                .then_some(modal);
        }
        // Floating borders are above tiled panes' status lines as well as their interiors.
        for &pane_key in &panes {
            let floating = input.with_registry(|registry| {
                let pane = registry
                    .pane(pane_key)
                    .expect("ordered pane disappeared");
                let window = registry
                    .window_storage(window)
                    .expect("selected window disappeared");
                pane.is_floating(window.layout())
            });
            if floating && self.pane_contains_with_scrollbar(pane_key, x, y, false, Some(active_hides)) {
                return Some(pane_key);
            }
        }
        if status == PaneStatus::Top {
            // A top status line wins over the bottom border of the pane above it.
            for &pane_key in &panes {
                let on_status = input.with_registry(|registry| {
                    let pane = registry
                        .pane(pane_key)
                        .expect("ordered pane disappeared");
                    let window = registry
                        .window_storage(window)
                        .expect("selected window disappeared");
                    let geometry = pane.full_geometry(
                        window,
                        active_hides,
                        input
                            .screens()
                            .is_alternate(pane_key),
                    );
                    let (origin, size) = (geometry.origin, geometry.size);
                    pane.is_visible(window)
                        && !pane.is_floating(window.layout())
                        && x as i32 >= origin.x
                        && x <= (origin.x + size.width as i32) as u32
                        && y as i32 == origin.y - 1
                });
                if on_status {
                    return Some(pane_key);
                }
            }
        }
        panes
            .into_iter()
            .find(|&pane| {
                self.pane_contains_with_scrollbar(pane, x, y, status == PaneStatus::Top, Some(active_hides))
            })
    }

    /// Tests visible full pane geometry, including the requested top-status hit area.
    /// Ports `window_pane_contains()` edge rules; requires registered pane/parent storage.
    /// Hidden panes return false; floating border choice is resolved outside the registry borrow.
    pub fn pane_contains(&self, key: PaneKey, x: u32, y: u32, top_status: bool) -> bool {
        self.pane_contains_with_scrollbar(key, x, y, top_status, None)
    }

    /// Shares the window-level mode snapshot across ordered hit-test candidates.
    fn pane_contains_with_scrollbar(
        &self,
        key: PaneKey,
        x: u32,
        y: u32,
        top_status: bool,
        active_hides: Option<bool>,
    ) -> bool {
        let input = self.input;
        let (geometry, floating, visible) = input.with_registry(|registry| {
            let pane = registry
                .pane(key)
                .expect("selected pane disappeared");
            let window = registry
                .window_storage(
                    pane.window_key()
                        .expect("pane has no window"),
                )
                .expect("pane window disappeared");
            let active_hides = active_hides.unwrap_or_else(|| {
                pane.scrollbar_modes(registry, window)
                    .active_hides
            });
            (
                pane.full_geometry(
                    window,
                    active_hides,
                    input
                        .screens()
                        .is_alternate(key),
                ),
                pane.is_floating(window.layout()),
                pane.is_visible(window),
            )
        });
        if !visible {
            return false;
        }
        let lines = if floating {
            super::appearance::pane_border_lines(input.mux(), input.globals(), key)
        } else {
            PaneBorderLines::PANE_LINES_NONE
        };
        contains_point(geometry, x, y, floating, lines, top_status)
    }

    /// Finds the directional neighbor using the window's inherited border-status policy.
    /// Ports `window_pane_find_up/down/left/right()`; requires registered pane and retained parent.
    /// Returns `None` for no adjacent overlapping edge and reads options only outside registry borrows.
    pub fn adjacent_pane(&self, key: PaneKey, direction: Direction) -> Option<PaneKey> {
        let input = self.input;
        let window_key = input.with_registry(|registry| {
            registry
                .pane(key)
                .expect("direction source disappeared")
                .window_key()
                .expect("direction source has no window")
        });
        let status = self.pane_status(window_key);
        input.with_registry(|registry| {
            let pane = registry
                .pane(key)
                .expect("direction source disappeared");
            let window = registry
                .window_storage(window_key)
                .expect("pane parent disappeared");
            let active_hides = pane
                .scrollbar_modes(registry, window)
                .active_hides;
            window.adjacent_pane(registry, input.screens(), pane, direction, status, active_hides)
        })
    }
}

/// Includes floating borders and the reserved scrollbar side, clipping negative starts only.
fn floating_damage_area(area: Rect<i32>, scrollbar_left: i32, scrollbar_right: i32) -> Option<Rect<u32>> {
    let Rect {
        origin,
        size,
    } = area;
    let x0 = (origin.x - 1 - scrollbar_left).max(0);
    let y0 = (origin.y - 1).max(0);
    let x1 = origin.x + size.width as i32 + scrollbar_right;
    let y1 = origin.y + size.height as i32;
    if x1 < x0 || y1 < y0 {
        return None;
    }
    Some(Rect {
        origin: Point {
            x: x0 as u32,
            y: y0 as u32,
        },
        size: Size {
            width: (x1 - x0 + 1) as u32,
            height: (y1 - y0 + 1) as u32,
        },
    })
}

/// Extracts a command name with tmux's quoting, prefix and absolute-path byte rules.
pub fn parse_window_name(utf8: &WidthTable, input: &[u8]) -> BString {
    let input = c_string_bytes(input);
    let name = input
        .strip_prefix(b"\"")
        .unwrap_or(input);
    let name = name
        .split(|&byte| byte == b'"')
        .next()
        .expect("split yields at least one piece");
    let name = name
        .strip_prefix(b"exec ")
        .unwrap_or(name);
    let start = match name
        .iter()
        .position(|byte| !matches!(byte, b' ' | b'-'))
    {
        Some(start) => start,
        None => name.len(),
    };
    let mut name = name[start..]
        .split(|&byte| byte == b' ')
        .next()
        .expect("split yields at least one piece");

    // In the required UTF-8 locale, C's byte-wise alnum/punct classes are exactly ASCII graphic bytes.
    while name.len() > 1 && !name[name.len() - 1].is_ascii_graphic() {
        name = &name[..name.len() - 1];
    }
    if name.starts_with(b"/") {
        name = match name
            .iter()
            .rposition(|&byte| byte != b'/')
        {
            Some(end) => name[..=end]
                .rsplit(|&byte| byte == b'/')
                .next()
                .expect("split yields at least one piece"),
            None => b"/",
        };
    }
    clean_name(utf8, name, false).unwrap_or_default()
}

/// Applies the edge rules from `window_pane_contains()` and `window_get_active_at()`.
/// Geometry includes reserved scrollbars but not borders. Borderless floats use exclusive
/// right/bottom edges; other panes include them, with top/left borders added when requested.
fn contains_point(
    geometry: Rect<i32>,
    x: u32,
    y: u32,
    floating: bool,
    lines: PaneBorderLines,
    top_status: bool,
) -> bool {
    if floating && lines == PaneBorderLines::PANE_LINES_NONE {
        return x as i32
            >= geometry
                .origin
                .x
            && (x as i32)
                < geometry
                    .origin
                    .x
                    + geometry
                        .size
                        .width as i32
            && y as i32
                >= geometry
                    .origin
                    .y
            && (y as i32)
                < geometry
                    .origin
                    .y
                    + geometry
                        .size
                        .height as i32;
    }
    let left = geometry
        .origin
        .x
        - i32::from(floating);
    let top = geometry
        .origin
        .y
        - i32::from(floating || top_status);
    x as i32 >= left
        && x <= (geometry
            .origin
            .x
            + geometry
                .size
                .width as i32) as u32
        && y as i32 >= top
        && y <= (geometry
            .origin
            .y
            + geometry
                .size
                .height as i32) as u32
}

#[cfg(test)]
mod tests {
    use soma_emulator::screen::screen::Screen;
    use soma_kernel::geometry::Point;
    use soma_kernel::mux_id::WindowId;
    use soma_process::pane::pane_process_registry::PaneProcessRegistry;

    use super::*;
    use crate::test_fixtures;
    use crate::test_fixtures::MuxFixture;
    use crate::window::pane::Pane;
    use crate::window::panes::Panes;

    /// These synchronous flag writes have no callback; pin their effect points without production hooks.
    #[test]
    fn invalidation_effect_points_keep_c_order() {
        let source = include_str!("windows.rs");
        let resize = include_str!("../../../soma-server/src/window_resizes.rs")
            .split_once("pub(crate) fn resize_window(")
            .unwrap()
            .1;
        let resize = resize
            .split_once("/// Window size policy")
            .unwrap()
            .0;
        let mut remaining = resize;
        for step in [
            "windows.commit_size",
            "resize_window_menu",
            "ServerActions::new(server).redraw_window",
            "windows.commit_pixels",
        ] {
            remaining = remaining
                .split_once(step)
                .unwrap()
                .1;
        }
        let pixels = source
            .split_once("pub fn commit_pixels(")
            .unwrap()
            .1;
        assert!(
            pixels
                .find("window.set_pixels(pixels)")
                .unwrap()
                < pixels
                    .find("window.bump_redraw_scene_generation()")
                    .unwrap()
        );
        let clear = source
            .split_once("pub fn clear_link_flags(")
            .unwrap()
            .1;
        let clear = clear
            .split_once("/// Snapshot public window order")
            .unwrap()
            .0;
        let mut remaining = clear;
        for step in [
            "for key in links",
            "intersects(WinLinkFlags::ALERTS)",
            "link.clear_alerts()",
            "fx.push(MuxEffect::Invalidate(Invalidation::StatusSession",
        ] {
            remaining = remaining
                .split_once(step)
                .unwrap()
                .1;
        }
        let floating = source
            .split_once("pub fn redraw_floating_pane(")
            .unwrap()
            .1;
        let floating = floating
            .split_once("/// Data step of `window_lost_pane()")
            .unwrap()
            .0;
        assert!(
            floating
                .find("for area in [old, new]")
                .unwrap()
                < floating
                    .find("fx.push(MuxEffect::Invalidate(Invalidation::StatusWindow")
                    .unwrap()
        );
    }

    #[test]
    fn floating_top_borders_win_over_tiled_status_lines_but_not_modal_panes() {
        use crate::{layout, window};
        let fixture = MuxFixture::new();
        let mux = fixture.mux();
        let (window, tiled, floating) = fixture.split_window(81, 24);
        mux.with_registry_mut(|registry| {
            let cell = registry
                .pane(floating)
                .unwrap()
                .layout_cell()
                .unwrap();
            let owner = registry
                .window_mut(window)
                .unwrap();
            owner
                .options_mut()
                .set_number(b"pane-border-status", 1);
            owner
                .layout_mut()
                .set_floating(cell, true);
            owner
                .layout_mut()
                .set_size(cell, 20, 6, 5, 1);
            owner.move_pane_in_z_order(floating, 0);
        });
        fixture.fix_panes(window);

        assert_eq!(Windows::new(mux).pane_at(window, 10, 0), Some(floating));
        let modal = fixture.add_pane(window, Some(floating), Default::default());
        let cell = mux.with_registry_mut(|registry| {
            layout_floating_pane(
                registry
                    .window_mut(window)
                    .unwrap(),
                None,
                window::layout_types::LayoutGeometry {
                    sx: 20,
                    sy: 6,
                    xoff: 4,
                    yoff: 1,
                },
            )
        });
        layout::layout_tree::step_layout_assign_pane(mux, window, cell, modal);
        fixture.fix_panes(window);
        assert_eq!(Windows::new(mux).pane_at(window, 10, 0), Some(floating));

        mux.with_registry_mut(|registry| {
            registry
                .window_mut(window)
                .unwrap()
                .begin_modal(modal)
        });
        assert_eq!(Windows::new(mux).pane_at(window, 10, 0), Some(modal));
        assert_eq!(Windows::new(mux).pane_at(window, 10, 2), Some(modal));
        assert_eq!(Windows::new(mux).pane_at(window, 60, 0), None);
        mux.with_registry_mut(|registry| {
            let owner = registry
                .window_mut(window)
                .unwrap();
            owner.begin_modal(tiled);
        });
        assert_eq!(Windows::new(mux).pane_at(window, 10, 0), None);
    }

    mod window_naming {
        use soma_kernel::geometry::Size;

        use super::*;

        /// Given no command words, when naming a window, then the login-shell prefix and path are stripped.
        #[test]
        fn default_name_uses_the_active_panes_shell() {
            // Given
            let fixture = MuxFixture::bare();
            let mux = fixture.mux();
            let pane = test_fixtures::model_pane(mux, Size::default());
            mux.with_pane_process_mut(pane, |record| {
                record
                    .process_mut()
                    .set_shell(BString::from(b"-/bin/sh"))
            })
            .unwrap();
            let window = mux.with_registry(|registry| {
                let pane = registry
                    .pane(pane)
                    .unwrap();
                pane.window_key()
                    .unwrap()
            });

            // When / Then
            assert_eq!(Windows::default_name(mux, window), b"sh", "shell-derived window name");
        }
    }

    mod rename_interval {
        use soma_kernel::geometry::Size;

        use super::*;

        /// Given a rename sample near a second boundary, when checked, then the interval keeps microseconds.
        #[test]
        fn elapsed_time_crosses_seconds_and_expires_at_the_exact_interval() {
            // Given
            let fixture = MuxFixture::bare();
            let mut window = test_fixtures::window(fixture.mux(), Size::default());
            window.touch_name_time(Timestamp::new(123, 800_000_000).unwrap());
            let cases = [
                (123, 800_000, 500_000),
                (123, 800_001, 499_999),
                (124, 0, 300_000),
                (124, 299_999, 1),
                (124, 300_000, 0),
                (124, 300_001, 0),
                (125, 0, 0),
                (123, 799_999, 0),
            ];
            for (seconds, microseconds, expected) in cases {
                // When
                let remaining =
                    window.name_time_remaining(Timestamp::new(seconds, microseconds * 1_000).unwrap());
                // Then
                assert_eq!(remaining, expected, "sample {seconds}.{microseconds:06}");
            }
        }
    }

    mod command_names {
        use super::*;

        /// Given UTF-8 commands, naming preserves interior characters and trims non-ASCII suffix bytes.
        #[test]
        fn four_byte_characters_follow_command_name_boundaries() {
            // Given
            let fixture = MuxFixture::bare();
            let cases = [("exec /bin/w😀x arg", "w😀x"), ("\"w😀x arg\"", "w😀x"), ("w😀", "w")];

            for (input, expected) in cases {
                // When
                let name = parse_window_name(
                    fixture
                        .mux()
                        .widths(),
                    input.as_bytes(),
                );
                // Then
                assert_eq!(name.as_slice(), expected.as_bytes(), "input {input:?}");
            }
        }

        /// Given quoted commands, paths and byte suffixes, when naming a window, then C's byte rules are retained.
        #[test]
        fn quoting_prefixes_basename_and_trimming_match_c() {
            // Given
            let fixture = MuxFixture::bare();
            let cases: &[(&[u8], &[u8])] = &[
                (b"vim", b"vim"),
                (b"\"exec  -vim foo\"", b"vim"),
                (b"--x", b"x"),
                (b"", b""),
                (b"  ", b""),
                (b"a/b/", b"a/b/"),
                (b"exec ", b""),
                (b"vim-.", b"vim-."),
                (b"vim\t\n", b"vim"),
                (b"vim\x7f\xff", b"vim"),
                (b"\t", b""),
                (b"vim\tfoo", b""),
                (b"vim\"ignored", b"vim"),
                (b" exec vim", b"exec"),
                (b"/a/b///", b"b"),
                (b"/", b"/"),
                (b"//", b"/"),
                (b"///", b"/"),
                (b"vim\xc3\xa9", b"vim"),
                (b"\xc3\xa9", b""),
                // Printable under the UTF-8 `LC_CTYPE` tmux selects, so not octal-escaped.
                (b"\xc3\xa9x", b"\xc3\xa9x"),
                (b"\xffx", b""),
                (b"vim\0ignored", b"vim"),
            ];
            for &(input, expected) in cases {
                // When
                let name = parse_window_name(
                    fixture
                        .mux()
                        .widths(),
                    input,
                );
                // Then
                assert_eq!(name.as_slice(), expected, "input {input:?}");
            }
        }
    }

    #[test]
    fn containment_distinguishes_tiled_floating_and_borderless_edges() {
        let geometry = Rect {
            origin: Point {
                x: 3,
                y: 4,
            },
            size: Size {
                width: 5,
                height: 6,
            },
        };
        let border = PaneBorderLines::PANE_LINES_SINGLE;
        assert!(contains_point(geometry, 8, 10, false, border, false));
        assert!(!contains_point(geometry, 2, 3, false, border, false));
        assert!(contains_point(geometry, 2, 3, true, border, false));
        assert!(!contains_point(geometry, 8, 10, true, PaneBorderLines::PANE_LINES_NONE, false));
        assert!(contains_point(geometry, 3, 3, false, border, true));
    }

    mod pane_status {
        use soma_config::options::option_def::OptionDef;

        use super::{PaneStatus, Windows};
        use crate::test_fixtures;
        use crate::test_fixtures::MuxFixture;

        /// Global fallback and a window-local override both keep floating-only status disabled.
        #[test]
        fn local_and_inherited_choices_use_the_tiled_policy() {
            let fixture = MuxFixture::bare();
            let mux = fixture.mux();
            let globals = mux.globals();
            globals
                .global_window_options()
                .borrow_mut()
                .set_default(OptionDef::find(b"pane-border-status").unwrap(), None);
            let window = mux.with_registry_mut(|registry| {
                registry
                    .window_registry_mut()
                    .create_window(test_fixtures::window_empty())
            });
            for (value, expected) in [
                (0, PaneStatus::Off),
                (1, PaneStatus::Top),
                (2, PaneStatus::Bottom),
                (3, PaneStatus::Off),
                (4, PaneStatus::Off),
            ] {
                globals
                    .global_window_options()
                    .borrow_mut()
                    .set_number(b"pane-border-status", value);
                assert_eq!(Windows::new(mux).pane_status(window), expected, "global choice {value}");
                let (fallback, fallback_status) = if value == 2 {
                    (1, PaneStatus::Top)
                } else {
                    (2, PaneStatus::Bottom)
                };
                globals
                    .global_window_options()
                    .borrow_mut()
                    .set_number(b"pane-border-status", fallback);
                mux.with_registry_mut(|registry| {
                    registry
                        .window_mut(window)
                        .unwrap()
                        .options_mut()
                        .set_number(b"pane-border-status", value);
                });
                assert_eq!(Windows::new(mux).pane_status(window), expected, "local choice {value}");
                mux.with_registry_mut(|registry| {
                    registry
                        .window_mut(window)
                        .unwrap()
                        .options_mut()
                        .remove(b"pane-border-status");
                });
                assert_eq!(Windows::new(mux).pane_status(window), fallback_status);
            }
        }
    }

    mod links {
        use super::*;

        /// Given two alerted links to one window, when alerts clear, then both links keep their visited bits.
        #[test]
        fn clearing_alerts_fans_out_without_clearing_visits() {
            // Given
            let fixture = MuxFixture::bare();
            let mux = fixture.mux();
            let session = test_fixtures::register_session(mux, 0, b"alerts", 0);
            let (window, first) = test_fixtures::window_and_link(mux, session, 0);
            let second = mux.with_registry_mut(|registry| {
                registry
                    .winlinks_mut()
                    .add_winlink(session, 1)
                    .unwrap()
            });
            for link in [first, second] {
                Windows::new(mux).bind_link(link, window);
                mux.with_registry_mut(|registry| {
                    let link = registry
                        .winlink_mut(link)
                        .unwrap();
                    link.add_alerts(WinLinkFlags::ALERTS);
                    link.mark_visited();
                });
            }

            // When
            let mut fx = MuxEffects::new();
            Windows::new(mux).clear_link_flags(first, &mut fx);
            fx.discard();

            // Then
            mux.with_registry(|registry| {
                for link in [first, second] {
                    assert_eq!(
                        registry
                            .winlink(link)
                            .unwrap()
                            .flags(),
                        WinLinkFlags::VISITED
                    );
                }
                let window_state = registry
                    .window(window)
                    .unwrap();
                assert!(
                    !window_state
                        .flags()
                        .intersects(WindowFlags::ALERTFLAGS)
                );
                assert_eq!(
                    registry
                        .window_usage(window)
                        .unwrap()
                        .links,
                    2
                );
            });
        }
    }

    mod lifecycle {
        use soma_kernel::owners::window_owners::WindowRemoveError;

        use super::*;
        use crate::model_registry::ModelRegistry;
        use crate::test_fixtures::window_empty;

        mod link_retention {
            use super::*;

            /// Given two links and a pin, when links are released, then the window stays until the pin is gone.
            #[test]
            fn unlinking_does_not_remove_pinned_storage() {
                // Given
                let mut registry = ModelRegistry::new();
                let key = registry
                    .window_registry_mut()
                    .create_window(window_empty());
                registry
                    .retain_window_link(key)
                    .unwrap();
                registry
                    .retain_window_link(key)
                    .unwrap();
                registry
                    .pin_window(key)
                    .unwrap();

                // When
                registry
                    .release_window_link(key)
                    .unwrap();
                registry
                    .release_window_link(key)
                    .unwrap();

                // Then
                assert_eq!(
                    registry
                        .window_registry()
                        .window_references(key),
                    1,
                    "the pin still owns {key:?}"
                );
                assert!(
                    registry
                        .window(key)
                        .is_some(),
                    "unlink does not destroy {key:?}"
                );
                registry
                    .unpin_window(key)
                    .unwrap();
                assert_eq!(
                    registry
                        .window_registry()
                        .window_references(key),
                    0,
                    "all owners released {key:?}"
                );
                assert!(
                    registry
                        .window(key)
                        .is_some(),
                    "explicit destruction is still required"
                );
            }
        }

        #[test]
        fn registered_window_has_identity_and_counts_links_and_pins() {
            let mut registry = ModelRegistry::new();
            let key = registry
                .window_registry_mut()
                .create_window(window_empty());
            assert_eq!(registry.window_key_by_id(WindowId::new(0)), Some(key));
            assert_eq!(
                registry
                    .window(key)
                    .unwrap()
                    .key(),
                Some(key)
            );
            registry
                .retain_window_link(key)
                .unwrap();
            registry
                .pin_window(key)
                .unwrap();
            assert_eq!(
                registry
                    .window_registry()
                    .window_references(key),
                2
            );
            registry
                .window_mut(key)
                .unwrap()
                .mark_destroyed();
            assert!(matches!(registry.take_destroyed_window_if_orphaned(key), Err(WindowRemoveError::InUse(_))));
            registry
                .release_window_link(key)
                .unwrap();
            assert!(matches!(registry.take_destroyed_window_if_orphaned(key), Err(WindowRemoveError::InUse(_))));
            registry
                .unpin_window(key)
                .unwrap();
            assert!(
                registry
                    .take_destroyed_window_if_orphaned(key)
                    .unwrap()
                    .is_some()
            );
        }
    }

    mod selection {
        use super::*;

        mod named_targets {
            use soma_config::options;

            use super::*;

            /// A split with initialized pane screens so the real layout-fix phase can resize them safely.
            fn split_with_screens(fixture: &MuxFixture) -> (WindowKey, PaneKey, PaneKey) {
                let (window, left, right) = fixture.split_window(81, 24);
                let globals = fixture
                    .mux()
                    .globals();
                globals
                    .global_options()
                    .borrow_mut()
                    .set_default(options::option_def::OptionDef::find(b"extended-keys").unwrap(), None);
                for key in [left, right] {
                    let mut screen = Screen::default();
                    screen.init(
                        fixture
                            .emulator()
                            .screen_resources(),
                        40,
                        24,
                        0,
                    );
                    fixture
                        .mux()
                        .with_registry_and_screens_mut(|_, screens| {
                            *screens
                                .get_mut(key)
                                .unwrap()
                                .base_mut() = screen;
                        });
                }
                fixture.fix_panes(window);
                (window, left, right)
            }

            /// Given a horizontal split, when named coordinates are resolved, then pane keys follow screen geometry.
            #[test]
            fn named_targets_hit_panes_by_key() {
                // Given
                let fixture = MuxFixture::new();
                let mux = fixture.mux();
                let (window, left, right) = split_with_screens(&fixture);

                // When / Then
                assert_eq!(Windows::new(mux).find_string(window, b"top-right"), Some(right));
                assert_eq!(Windows::new(mux).find_string(window, b"left"), Some(left));
                assert_eq!(Windows::new(mux).find_string(window, b"middle"), None);
                assert_eq!(Windows::new(mux).find_string(window, b"TOP-RIGHT\0ignored"), Some(right));
            }

            /// Given a modal pane, when coordinates hit another pane, then the modal pane keeps exclusive selection.
            #[test]
            fn modal_panes_reject_hits_on_other_panes() {
                // Given
                let fixture = MuxFixture::new();
                let mux = fixture.mux();
                let (window, left, _) = split_with_screens(&fixture);
                mux.with_registry_mut(|registry| {
                    registry
                        .window_mut(window)
                        .unwrap()
                        .begin_modal(left)
                });

                // When / Then
                assert_eq!(Windows::new(mux).pane_at(window, 0, 0), Some(left));
                assert_eq!(Windows::new(mux).pane_at(window, 80, 0), None);
            }
        }
    }

    mod respawn {
        use super::*;
        use crate::model_registry::ModelRegistry;
        use crate::test_fixtures::window_empty;

        mod close_requirements {
            use super::*;

            /// Given a registered pane with no endpoints, when its window begins closing, then both entry points wait.
            #[test]
            fn root_queries_follow_the_parent_barrier() {
                // Given
                let fixture = MuxFixture::bare();
                let mux = fixture.mux();
                let pane = test_fixtures::model_pane(mux, Size::default());
                let window = mux.with_registry(|registry| {
                    let pane = registry
                        .pane(pane)
                        .unwrap();
                    pane.window_key()
                        .unwrap()
                });
                assert!(!Panes::new(mux).respawn_needs_close(pane), "no pane endpoint");
                assert!(!Windows::new(mux).respawn_needs_close(window), "no window endpoint");

                // When
                mux.with_registry_mut(|registry| {
                    registry
                        .window_mut(window)
                        .unwrap()
                        .start_pending_lifecycle(WindowPendingLifecycle::new(window, None));
                });

                // Then
                assert!(Panes::new(mux).respawn_needs_close(pane), "parent barrier gates pane respawn");
                assert!(Windows::new(mux).respawn_needs_close(window), "parent barrier gates window respawn");
            }

            /// Given a pane without endpoints, when its parent starts closing, then respawn waits for that barrier.
            #[test]
            fn a_parent_barrier_requires_close_even_without_endpoints() {
                // Given
                let mut registry = ModelRegistry::new();
                let window = registry
                    .window_registry_mut()
                    .create_window(window_empty());
                let mut owner = Pane::empty();
                owner.move_to_window(window);
                let pane = PaneRecordsMut::new(&mut registry).create_pane(owner);
                registry
                    .window_mut(window)
                    .unwrap()
                    .insert_pane_at(0, 0, pane);
                let processes = PaneProcessRegistry::default();
                assert!(!PaneRecords::new(&registry).pane_respawn_needs_close(pane, &processes));
                assert!(!PaneRecords::new(&registry).window_respawn_needs_close(window, &processes));

                // When
                registry
                    .window_mut(window)
                    .unwrap()
                    .start_pending_lifecycle(WindowPendingLifecycle::new(window, None));

                // Then
                assert!(PaneRecords::new(&registry).pane_respawn_needs_close(pane, &processes));
                assert!(PaneRecords::new(&registry).window_respawn_needs_close(window, &processes));
                assert!(
                    PaneRecordsMut::new(&mut registry)
                        .take_window_respawn_close(window, &processes)
                        .is_none()
                );
            }
        }
    }
}
