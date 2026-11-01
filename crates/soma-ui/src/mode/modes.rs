use soma_emulator::pane_screens::ScreenFlags;
use soma_kernel::model_key::{ClientPin, PaneKey, WindowKey};
use soma_mux::window::flags::PaneFlags;
use soma_platform::log::log_bytes::LogBytes;

use crate::mode::descriptor::WindowModeDescriptor;
use crate::mode::id::ModeId;
use crate::mode::mode_ctx::ModeCtx;
use crate::mode::window_mode_entry::WindowModeEntry;
use crate::ui_borrow::UiBorrow;

/// Mode stack data, presentation and teardown, without input-handler selection.
/// UI entries retain storage until nested dispatch finishes.
#[derive(Clone, Copy)]
pub struct Modes<'a> {
    ui: UiBorrow<'a>,
}

/// Window whose mode-managed zoom a freed entry asks its caller to undo with `server_unzoom_window()`.
#[must_use]
pub struct UnzoomRequest {
    /// Window whose zoom was managed by the mode and must now be restored by the caller.
    pub window: WindowKey,
}

/// Effects returned by VIEW teardown for immediate settlement by its lifecycle use case.
#[derive(Default)]
#[must_use]
pub struct ModeFreed {
    /// Pending restoration of mode-managed zoom, settled before releasing a retained client pin.
    pub unzoom: Option<UnzoomRequest>,
    /// Window requiring a full redraw after its mode presentation is removed.
    pub redraw_window: Option<WindowKey>,
    /// Released by the caller after unzoom and before restore-next or notifications.
    pub released_pin: Option<ClientPin>,
}

/// Exit progress after the current entry was unstacked and freed, before the next mode is restored.
#[must_use]
pub struct ReleasedMode {
    id: ModeId,
    exited_name: &'static [u8],
    kill: bool,
    /// Teardown effects the caller settles before the next mode is restored.
    freed: ModeFreed,
}

impl ReleasedMode {
    /// Borrows teardown effects for settlement before the next mode is restored.
    pub fn freed_mut(&mut self) -> &mut ModeFreed {
        &mut self.freed
    }
}

/// Exit progress after the next mode was restored and the pane marked, before its layout is fixed.
#[must_use]
pub struct ExitedMode {
    id: ModeId,
    exited_name: &'static [u8],
    current_name: Option<&'static [u8]>,
    kill: bool,
    /// Window the caller fixes the layout of before the exit is announced.
    window: WindowKey,
}

impl ExitedMode {
    /// Returns the exited mode's identity for transition notifications.
    pub fn id(&self) -> ModeId {
        self.id
    }

    /// Returns the exited mode's static name independently of this progress value's borrow.
    pub fn exited_name(&self) -> &'static [u8] {
        self.exited_name
    }

    /// Returns the restored mode's static name, or none when no mode remains.
    pub fn current_name(&self) -> Option<&'static [u8]> {
        self.current_name
    }

    /// Returns the window whose layout and presentation must be updated.
    pub fn window(&self) -> WindowKey {
        self.window
    }
}

/// Completed presentation teardown whose kill request must be settled before continuing.
#[must_use]
pub struct ModeExit {
    /// Pane selected by the exited entry's kill flag, after both notifications have finished.
    pub kill: Option<PaneKey>,
}

impl<'a> Modes<'a> {
    /// Creates a short-lived dispatch view without pinning any pane or entry.
    pub fn new(ui: UiBorrow<'a>) -> Self {
        Self {
            ui,
        }
    }

    /// Selects and enters the current dispatch in one borrow, without exposing its identity to adapters.
    pub fn with_current<T>(&self, pane: PaneKey, callback: impl FnOnce(&mut ModeCtx<'_>) -> T) -> Option<T> {
        let id = self
            .ui
            .with_pane_ui_mut(pane, |ui| {
                let id = ui.current_mode_id()?;
                ui.mode_entry_mut(id)
                    .expect("current mode entry disappeared")
                    .enter_dispatch();
                Some(id)
            })
            .flatten()?;
        Some(self.dispatch_entered(id, callback))
    }

    /// Compares the current typed kind without exporting an instance identity.
    pub fn is_current(&self, pane: PaneKey, descriptor: &'static WindowModeDescriptor) -> bool {
        self.ui
            .with_pane_ui(pane, |ui| {
                ui.current_mode_descriptor()
                    .is_some_and(|current| {
                        current
                            .kind()
                            .same_as(descriptor.kind())
                    })
            })
            .unwrap_or(false)
    }

    /// Moves an existing entry to the front and immediately publishes its geometry admission.
    pub fn reuse_entry(&self, pane: PaneKey, index: usize) -> ModeId {
        let id = self
            .ui
            .with_pane_ui_mut(pane, |ui| ui.move_mode_to_front(index))
            .expect("mode pane ui disappeared");
        self.update_scrollbar_mode(pane);
        id
    }

    /// Stacks an empty entry before its initializer can query the current mode identity.
    /// Target and source panes must remain registered through this data step.
    pub fn insert_entry(
        &self,
        pane_key: PaneKey,
        source_pane: Option<PaneKey>,
        descriptor: &'static WindowModeDescriptor,
    ) -> ModeId {
        let ui = self.ui;
        let instance = ui.new_mode_instance();
        let entry = ui
            .mux()
            .with_registry(|registry| {
                let pane = registry
                    .pane(pane_key)
                    .expect("mode pane disappeared");
                let source = source_pane.map(|key| {
                    registry
                        .pane(key)
                        .expect("source mode pane disappeared")
                });
                WindowModeEntry::new(pane, source, descriptor, instance)
            });
        let id = ui
            .with_pane_ui_mut(pane_key, |ui| ui.insert_mode_entry(0, entry))
            .expect("mode pane ui disappeared");
        self.update_scrollbar_mode(pane_key);
        id
    }

    /// Rechecks reentrant removal, drops rejected storage outside its borrow, or publishes its screen.
    pub fn finish_entry(&self, id: ModeId, initialized: bool) -> Option<ModeId> {
        let ui = self.ui;
        let entry_exists = ui
            .with_pane_ui(id.pane(), |pane| {
                pane.find_mode_entry(id)
                    .is_some()
            })
            .unwrap_or(false);
        if !entry_exists {
            return None;
        }
        if !initialized {
            let entry = ui
                .with_pane_ui_mut(id.pane(), |pane| {
                    let modes = pane.mode_ids();
                    let index = modes
                        .iter()
                        .position(|&candidate| candidate == id)
                        .expect("initializing mode remains in the stack");
                    pane.remove_mode_from_stack(index);
                    pane.take_mode_entry(id)
                })
                .expect("mode pane ui disappeared");
            self.update_scrollbar_mode(id.pane());
            drop(entry);
            return None;
        }
        ui.with_pane_ui_mut(id.pane(), |pane| {
            pane.mode_entry_mut(id)
                .expect("mode entry disappeared after initialization")
                .finish_initialization();
        })
        .expect("mode pane ui disappeared after initialization");
        Some(id)
    }

    /// Commits the entered mode's kill count and redraw/changed flags; the caller fixes the layout next.
    /// Returns the pane's current window, whose borders and status the announcement redraws.
    pub fn mark_entered(&self, id: ModeId, kill: i32) -> WindowKey {
        let ui = self.ui;
        let pane_key = id.pane();
        ui.with_pane_ui_mut(pane_key, |ui| {
            ui.mode_entry_mut(id)
                .expect("active mode entry disappeared")
                .set_kill_count(kill);
        })
        .expect("mode pane ui disappeared");
        self.mark_changed(pane_key)
    }

    /// Requests the pane's screen redraw and marks it changed after a mode transition.
    /// Returns the pane's window, which the transition's layout fix and redraws address.
    fn mark_changed(&self, pane_key: PaneKey) -> WindowKey {
        let ui = self.ui;
        ui.mux()
            .with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(pane_key)
                    .expect("mode pane disappeared");
                ui.mux()
                    .screens()
                    .insert_flags(pane_key, ScreenFlags::REDRAW | ScreenFlags::REDRAWSCROLLBAR);
                pane.insert_flags(PaneFlags::CHANGED);
                pane.window_key()
                    .expect("mode pane window key")
            })
    }

    /// Dispatches to an existing entry, including a removed entry retained by an enclosing callback.
    /// Returns `None` if its pane or entry is absent. Nested dispatch keeps storage alive;
    /// after normal callback return, the outermost dispatch reclaims a logically removed entry.
    pub fn with_mode<T>(&self, id: ModeId, callback: impl FnOnce(&mut ModeCtx<'_>) -> T) -> Option<T> {
        let found = self
            .ui
            .with_pane_ui_mut(id.pane(), |pane| {
                let Some(entry) = pane.mode_entry_mut(id) else {
                    return false;
                };
                entry.enter_dispatch();
                true
            })
            .unwrap_or(false);
        if !found {
            return None;
        }
        Some(self.dispatch_entered(id, callback))
    }

    /// Completes an entered dispatch through the same release protocol for explicit and current identities.
    fn dispatch_entered<T>(&self, id: ModeId, callback: impl FnOnce(&mut ModeCtx<'_>) -> T) -> T {
        let result = self
            .ui
            .with_mode(|input| {
                let mut context = ModeCtx::new(self.ui, input, id);
                callback(&mut context)
            });
        let release = self
            .ui
            .with_pane_ui_mut(id.pane(), |pane| {
                let Some(entry) = pane.mode_entry_mut(id) else {
                    return false;
                };
                entry.leave_dispatch()
            })
            .unwrap_or(false);
        if release {
            drop(self.take_entry(id));
        }
        result
    }

    /// Keeps a removed entry available during teardown and any enclosing mode dispatch.
    /// Requires a registered entry already removed from the stack. Marks it removed before
    /// calling `free`, then drops storage outside the UI borrow when no dispatch remains.
    /// Returns redraw and zoom requests, which the caller settles before continuing lifecycle work.
    pub fn release_entry(&self, id: ModeId) -> ModeFreed {
        let ui = self.ui;
        self.update_scrollbar_mode(id.pane());
        ui.with_pane_ui_mut(id.pane(), |pane| {
            let entry = pane
                .mode_entry_mut(id)
                .expect("mode entry disappeared during teardown");
            entry.mark_removed();
        })
        .expect("mode pane ui disappeared during teardown");
        let freed = ui.with_mode(|input| {
            let mut context = ModeCtx::new(ui, input, id);
            context.free()
        });
        let release = ui
            .with_pane_ui(id.pane(), |pane| {
                let Some(entry) = pane.find_mode_entry(id) else {
                    return false;
                };
                !entry.is_dispatching()
            })
            .unwrap_or(false);
        if release {
            drop(self.take_entry(id));
        }
        freed
    }

    /// Publishes the new current mode's geometry admission before any reentrant callback reads mux.
    fn update_scrollbar_mode(&self, key: PaneKey) {
        let mode = self
            .ui
            .with_pane_ui(key, |ui| ui.scrollbar_mode())
            .expect("mode pane ui disappeared");
        self.ui
            .mux()
            .with_registry_mut(|registry| {
                registry
                    .pane_mut(key)
                    .expect("mode pane disappeared")
                    .set_scrollbar_mode(mode);
            });
    }

    /// Takes entry storage after its final dispatch; callers drop it outside the UI borrow.
    pub(super) fn take_entry(&self, id: ModeId) -> Box<WindowModeEntry> {
        self.ui
            .with_pane_ui_mut(id.pane(), |pane| pane.take_mode_entry(id))
            .expect("registered mode entry disappeared")
    }

    /// Unstacks and frees the current mode, the first exit step of `window_pane_reset_mode()`.
    /// Returns `None` for a missing pane or empty stack. Unstacking precedes teardown so reentrant
    /// callbacks see the next mode.
    ///
    /// # Panics
    /// Panics if a stacked entry is absent.
    pub fn release_current(&self, pane_key: PaneKey) -> Option<ReleasedMode> {
        let removed = self
            .ui
            .with_pane_ui_mut(pane_key, |pane| {
                pane.current_mode_id()?;
                let id = pane.remove_mode_from_stack(0);
                let entry = pane.mode_entry(id);
                Some((
                    id,
                    entry
                        .descriptor()
                        .name()
                        .as_bytes(),
                    entry.kill_on_exit(),
                ))
            })
            .flatten();
        let (id, exited_name, kill) = removed?;
        let freed = self.release_entry(id);
        Some(ReleasedMode {
            id,
            exited_name,
            kill,
            freed,
        })
    }

    /// Restores the next mode only after teardown has finished, then marks the pane changed.
    /// The caller fixes the returned window's layout before announcing the exit.
    ///
    /// # Panics
    /// Panics if teardown removed the pane or its window.
    pub fn mark_exited(&self, released: ReleasedMode) -> ExitedMode {
        let ReleasedMode {
            id,
            exited_name,
            kill,
            freed: _,
        } = released;
        self.restore_next(id.pane());
        let current_name = self
            .ui
            .with_pane_ui(id.pane(), |ui| {
                ui.current_mode_descriptor()
                    .map(|mode| {
                        mode.name()
                            .as_bytes()
                    })
            })
            .flatten();
        let window = self.mark_changed(id.pane());
        ExitedMode {
            id,
            exited_name,
            current_name,
            kill,
            window,
        }
    }

    /// Completes the exit's data step after the caller has published both transition notifications.
    pub fn finish_exit(exited: ExitedMode) -> ModeExit {
        let ExitedMode {
            id,
            kill,
            ..
        } = exited;
        ModeExit {
            kill: kill.then_some(id.pane()),
        }
    }

    /// Restores the next mode after `window_pane_reset_mode()` teardown, including its original log lines.
    /// Resizing may reenter, so no UI/model borrow crosses dispatch.
    ///
    /// # Panics
    /// Panics if the target pane disappears during teardown.
    fn restore_next(&self, pane_key: PaneKey) {
        let ui = self.ui;
        let next = ui
            .with_pane_ui(pane_key, |ui| {
                ui.current_mode_id()
                    .map(|id| {
                        (
                            id,
                            ui.mode_entry(id)
                                .descriptor(),
                        )
                    })
            })
            .flatten();
        let next = ui
            .mux()
            .with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(pane_key)
                    .expect("mode pane disappeared during teardown");
                match next {
                    Some((id, descriptor)) => Some((id, descriptor, pane.size())),
                    None => {
                        pane.remove_flags(PaneFlags::UNSEENCHANGES);
                        None
                    }
                }
            });
        if let Some((next_id, next_descriptor, size)) = next {
            soma_platform::log_debug!(
                "window_pane_reset_mode: next mode is {}",
                LogBytes::new(
                    next_descriptor
                        .name()
                        .as_bytes()
                )
            );
            self.with_mode(next_id, |mode| mode.resize(size.width, size.height));
        } else {
            soma_platform::log_debug!("window_pane_reset_mode: no next mode");
        }
    }
}
