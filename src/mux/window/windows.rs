use super::*;
use crate::format::{FormatFlags, FormatTag};
use crate::geometry::Size;
use crate::mux::names::parse_window_name;
use jiff::Timestamp;
use std::time::Duration;
use tokio::time::Instant;

/// Window orchestration over the root; effects run outside registry borrows.
#[derive(Clone, Copy)]
pub(crate) struct Windows<'a> {
    core: &'a CoreState,
}

impl<'a> Windows<'a> {
    pub(crate) fn new(core: &'a CoreState) -> Self {
        Self {
            core,
        }
    }

    /// Releases link ownership, notifying before the final owner tears the window down.
    fn release_link(&self, key: WindowKey, source: &[u8]) {
        let core = self.core;
        let references = core.with_registry(|registry| {
            registry
                .window_registry()
                .window_references(key)
        });
        if references == 1 {
            let mut target = FindState::default();
            target.fill_from_window(core, key, FindFlags::empty());
            let mut payload = NotificationData::new();
            payload.set_target_keys(core, &target);
            payload.set_window_key(core, b"window", key);
            core.events()
                .fire(Notification::WindowClosed(payload));
        }
        let remaining = core.with_registry_mut(|registry| {
            if registry
                .release_window_link(key)
                .is_err()
            {
                return None;
            }
            let usage = registry.window_usage(key)?;
            Some(usage.links + usage.pins)
        });
        let Some(remaining) = remaining else {
            crate::fatalx!("failed to release window link");
        };
        let id = core.with_registry(|registry| {
            registry
                .window(key)
                .expect("released window disappeared")
                .id()
        });
        crate::log_debug!("window_release_link: @{} {}, now {}", id.get(), LogBytes::new(source), remaining);
        if remaining == 0 {
            self.destroy_window(key);
        }
    }

    /// Rebinds a session link without holding a registry borrow across release notifications or destruction.
    pub(crate) fn set_link_window(&self, link_key: WinLinkKey, key: WindowKey) {
        let core = self.core;
        let previous = core.with_registry(|registry| {
            registry
                .winlink(link_key)
                .expect("registered link disappeared")
                .window_key()
        });
        if previous == Some(key) {
            return;
        }
        if let Some(previous) = previous {
            core.with_registry_mut(|registry| {
                registry
                    .window_mut(previous)
                    .expect("linked window disappeared")
                    .remove_winlink_key(link_key);
            });
            self.release_link(previous, b"winlink_set_window");
        }
        core.with_registry_mut(|registry| {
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
                .unwrap_or_else(|_| crate::fatalx!("failed to retain window link"));
        });
    }

    /// Removes a live or detached session link after releasing its window ownership.
    pub(crate) fn remove_link(&self, key: WinLinkKey, detached: Option<&mut WinLinkMap>) {
        let core = self.core;
        let (window, session, index) = core.with_registry(|registry| {
            let link = registry
                .winlink(key)
                .expect("removed link disappeared");
            (
                link.window_key(),
                link.session_key()
                    .expect("link owner key"),
                link.index(),
            )
        });
        if let Some(window) = window {
            core.with_registry_mut(|registry| {
                registry
                    .window_mut(window)
                    .expect("linked window disappeared")
                    .remove_winlink_key(key);
            });
            self.release_link(window, b"winlink_remove");
        }
        match detached {
            Some(links) => {
                links.remove(&index);
            }
            None => core.with_registry_mut(|registry| {
                let session = registry
                    .session_mut(session)
                    .expect("link owner disappeared");
                session
                    .windows_mut()
                    .remove(&index);
            }),
        }
        core.defer_free(DeferredFree::WinLink(key));
    }

    /// Clears window alerts and fans the change out to every reverse link before refreshing session status.
    pub(crate) fn clear_link_flags(&self, key: WinLinkKey) {
        let core = self.core;
        let window_key = core.with_registry(|registry| {
            let link = registry
                .winlink(key)
                .expect("registered link disappeared");
            link.window_key()
                .expect("registered link has no window key")
        });
        let links = core.with_registry_mut(|registry| {
            let window = registry
                .window_mut(window_key)
                .expect("linked window disappeared");
            window.clear_alerts();
            window
                .winlinks()
                .to_vec()
        });
        for key in links {
            let session = core.with_registry_mut(|registry| {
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
                crate::app::server_actions::ServerActions::new(core).status_session(key);
            }
        }
    }

    /// Snapshot public window order before running effects that may change membership.
    pub(crate) fn keys(&self) -> smallvec::SmallVec<[WindowKey; 8]> {
        self.core
            .with_registry(|registry| {
                registry
                    .window_keys()
                    .collect()
            })
    }

    pub(crate) fn update_offset(&self, key: WindowKey) {
        TtyViewport::update_window(self.core, key);
    }

    /// Debounces automatic naming, releasing model borrows before format expansion and notifications.
    pub(crate) fn check_name(&self, key: WindowKey) {
        let core = self.core;
        let snapshot = core.with_registry(|registry| {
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
        });
        let Some((id, active, changed)) = snapshot else { return };
        let owner = OptionOwner::Window(key);
        if option_number(core, owner, b"automatic-rename") == 0 {
            return;
        }
        if !changed {
            crate::log_debug!("@{} active pane not changed", id.get());
            return;
        }
        crate::log_debug!("@{} active pane changed", id.get());
        let now = Timestamp::now();
        let time_left = core.with_registry(|registry| {
            registry
                .window(key)
                .expect("named window must be live")
                .name_time_remaining(now)
        });
        if time_left != 0 {
            let deadline_owner = DeadlineOwner::Window(key);
            if !core.is_armed(deadline_owner, DeadlineKind::WindowName) {
                crate::log_debug!("@{} name timer queued ({} left)", id.get(), time_left);
                let order = core.with_registry(|registry| {
                    let window = registry
                        .window(key)
                        .expect("named window must be live");
                    window
                        .name_deadline_order()
                        .expect("registered window has no name deadline order")
                });
                let deadline = Instant::now() + Duration::from_micros(time_left as u64);
                core.arm(deadline_owner, DeadlineKind::WindowName, order, deadline);
            } else {
                crate::log_debug!("@{} name timer already queued ({} left)", id.get(), time_left);
            }
            return;
        }
        core.with_registry_mut(|registry| {
            registry
                .window_mut(key)
                .expect("named window must be live")
                .touch_name_time(now)
        });
        core.disarm(DeadlineOwner::Window(key), DeadlineKind::WindowName);
        core.with_registry_mut(|registry| {
            registry
                .pane_mut(active)
                .expect("active pane must be live")
                .remove_flags(PaneFlags::CHANGED)
        });
        let new_name = self.formatted_name(key);
        let has_new_name = core.with_registry(|registry| {
            let window = registry
                .window(key)
                .expect("named window must be live");
            if new_name.as_slice() == window.name() {
                crate::log_debug!("@{} name not changed (still {})", id.get(), LogBytes(window.name()));
                return false;
            }
            crate::log_debug!(
                "@{} new name {} (was {})",
                id.get(),
                LogBytes(&new_name),
                LogBytes(window.name())
            );
            true
        });
        if has_new_name {
            self.set_name(key, &new_name, true);
            crate::app::server_actions::ServerActions::new(core).redraw_window_borders(key);
            crate::app::server_actions::ServerActions::new(core).status_window(key);
        }
    }

    /// Derives the initial name from the active pane's command, falling back to its shell.
    pub(crate) fn default_name(&self, key: WindowKey) -> BString {
        let core = self.core;
        let source = core.with_registry(|registry| {
            let window = registry
                .window(key)
                .expect("named window must be live");
            let Some(active) = window.active_key() else {
                return BString::default();
            };
            let pane = registry
                .pane(active)
                .expect("active pane must be live");
            let command = crate::command::cmd::cmd_stringify_words(
                core.utf8(),
                pane.argv()
                    .iter()
                    .map(|argument| argument.as_slice()),
            );
            if command.is_empty() {
                BString::from(
                    pane.shell()
                        .expect("active pane has a shell"),
                )
            } else {
                command
            }
        });
        parse_window_name(core.utf8(), &source)
    }

    // Isolate format and mode setup from the rename debounce and commit phases.
    fn formatted_name(&self, key: WindowKey) -> BString {
        let core = self.core;
        let id = core.with_registry(|registry| {
            registry
                .window(key)
                .expect("rename window disappeared")
                .id()
        });
        let mut format = FormatTree::new(core, None, None, FormatTag::Window(id), FormatFlags::empty());
        let mode = core.with_registry(|registry| {
            let window = registry
                .window(key)
                .expect("rename window disappeared");
            let pane = registry
                .pane(
                    window
                        .active_key()
                        .expect("rename window has no active pane"),
                )
                .expect("rename pane disappeared");
            format.defaults_window(Some(window));
            format.set_pane(Some(pane));
            pane.current_mode_id()
        });
        if let Some(mode) = mode {
            format.add_mode_defaults(mode);
        }
        let template =
            crate::config::options::string(core, OptionOwner::Window(key), b"automatic-rename-format");
        format.expand(&template)
    }

    pub(crate) fn resize(
        &self,
        key: WindowKey,
        size: Size,
        horizontal_pixels: Option<u32>,
        vertical_pixels: Option<u32>,
    ) {
        let core = self.core;
        let horizontal_pixels =
            horizontal_pixels.map(|pixels| if pixels == 0 { DEFAULT_XPIXEL as u32 } else { pixels });
        let vertical_pixels =
            vertical_pixels.map(|pixels| if pixels == 0 { DEFAULT_YPIXEL as u32 } else { pixels });
        let has_menu = core.with_registry_mut(|registry| {
            let window = registry
                .window_mut(key)
                .expect("resized window disappeared");
            crate::log_debug!(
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
            if let Some(menu) = window
                .menu_mut()
                .as_deref_mut()
            {
                menu.resize(size);
                true
            } else {
                false
            }
        });
        // Menu clipping and redraw precede the pixel-size commit, as in the upstream resize path.
        if has_menu {
            crate::app::server_actions::ServerActions::new(core).redraw_window(key);
        }
        core.with_registry_mut(|registry| {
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
    pub(crate) fn retain_window(&self, key: WindowKey, source: &[u8]) {
        let (id, references) = self
            .core
            .with_registry_mut(|registry| {
                registry
                    .pin_window(key)
                    .expect("failed to pin window");
                let window = registry
                    .window(key)
                    .expect("pinned window disappeared");
                (window.id(), WindowRegistry::new(registry).window_references(key))
            });
        crate::log_debug!("window_add_ref: @{} {}, now {}", id.get(), LogBytes::new(source), references);
    }

    /// Releases a pin, notifying before the final owner tears the window down.
    pub(crate) fn release_window(&self, key: WindowKey, source: &[u8]) {
        let core = self.core;
        let (id, references) = core.with_registry(|registry| {
            let references = registry
                .window_registry()
                .window_references(key);
            let window = registry
                .window(key)
                .expect("released window disappeared");
            (window.id(), references)
        });
        // Notifications run while the pin still keeps storage alive, outside the registry borrow.
        if references == 1 {
            core.events()
                .fire(Notification::WindowClosed(NotificationData::for_window(core, key)));
        }
        let remaining = core.with_registry_mut(|registry| {
            registry
                .unpin_window(key)
                .expect("failed to unpin window");
            registry
                .window_registry()
                .window_references(key)
        });
        crate::log_debug!("window_remove_ref: @{} {}, now {}", id.get(), LogBytes::new(source), remaining);
        if remaining == 0 {
            self.destroy_window(key);
        }
    }

    /// Commits activity before queuing the activity alert.
    pub(crate) fn update_activity(&self, key: WindowKey) {
        self.core
            .with_registry_mut(|registry| {
                registry
                    .window_mut(key)
                    .expect("activity window disappeared")
                    .touch_activity();
            });
        crate::mux::alerts::Alerts::new(self.core).queue(key, crate::mux::alerts::AlertFlags::ACTIVITY);
    }

    /// Cleans the new name and publishes the old and new names after committing it.
    pub(crate) fn set_name(&self, key: WindowKey, new_name: &[u8], untrusted: bool) {
        let core = self.core;
        let Some(name) = clean_name(core.utf8(), crate::platform::bytes::c_string_bytes(new_name), untrusted)
        else {
            return;
        };
        let previous_name = core.with_registry_mut(|registry| {
            registry
                .window_mut(key)
                .expect("renamed window disappeared")
                .rename(name)
        });
        let mut target = FindState::default();
        target.fill_from_window(core, key, FindFlags::empty());
        let mut payload = NotificationData::new();
        payload.set_target_keys(core, &target);
        payload.set_window_key(core, b"window", key);
        payload.set(b"old_name", &previous_name);
        core.with_registry(|registry| {
            let window = registry
                .window(key)
                .expect("renamed window disappeared");
            payload.set(b"new_name", window.name());
        });
        core.events()
            .fire(Notification::WindowRenamed(payload));
    }

    /// Whether a respawn must first close this window's endpoints or pending lifecycle.
    pub(crate) fn respawn_needs_close(&self, key: WindowKey) -> bool {
        self.core
            .with_registry(|registry| PaneRecords::new(registry).window_respawn_needs_close(key))
    }

    /// Pins the first respawn request and queues later requests behind the existing close barrier.
    pub(crate) fn request_respawn(&self, key: WindowKey, request: OwnedRespawnRequest) {
        let already_pending = self
            .core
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
        self.core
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

    pub(crate) fn create_window(&self, width: u32, height: u32, xpixel: u32, ypixel: u32) -> WindowKey {
        let core = self.core;
        let orders = (core.new_deadline_order(), core.new_deadline_order(), core.new_deadline_order());
        let owner = OptionOwner::GlobalWindow;
        let scrollbar = ScrollbarMode::from_option(option_number(core, owner, b"pane-scrollbars"));
        let scrollbar_position =
            ScrollbarPosition::from_option(option_number(core, owner, b"pane-scrollbars-position"));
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
        let key =
            core.with_registry_mut(|registry| WindowRegistryMut::new(registry).create_window(Box::new(window)));
        self.update_activity(key);
        core.with_registry(|registry| {
            let window = registry
                .window(key)
                .expect("new window disappeared");
            crate::log_debug!(
                "window_create: @{} create {}x{} ({}x{})",
                window
                    .id()
                    .get(),
                width,
                height,
                window
                    .pixels()
                    .width,
                window
                    .pixels()
                    .height
            );
        });
        key
    }

    pub(super) fn reclaim_window_storage(&self, key: WindowKey) {
        let removed = self
            .core
            .with_registry_mut(|registry| registry.take_destroyed_window_if_orphaned(key));
        match removed {
            Ok(owner) => drop(owner),
            Err(_) => crate::fatalx!("failed to remove window root"),
        }
    }

    /// Updates focus for the current pane only after releasing the window lookup.
    pub(crate) fn update_focus(&self, key: Option<WindowKey>) {
        let active = self
            .core
            .with_registry(|registry| {
                let window = registry.window_storage(key?)?;
                crate::log_debug!(
                    "window_update_focus: @{}",
                    window
                        .id()
                        .get()
                );
                window.active_key()
            });
        self.core
            .panes()
            .update_focus(active);
    }

    /// Redraws incoming and outgoing active styles while keeping a selected floating pane foremost.
    pub(crate) fn redraw_active_switch(&self, window_key: WindowKey, key: PaneKey) {
        let core = self.core;
        let selection = core.with_registry(|registry| {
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
        core.with_registry_mut(|registry| {
            registry
                .pane_mut(key)
                .expect("incoming pane disappeared")
                .redraw_active_style()
        });
        if floating {
            core.with_registry_mut(|registry| {
                registry
                    .window_mut(window_key)
                    .expect("incoming pane window disappeared")
                    .move_pane_in_z_order(key, 0);
            });
            core.with_registry_mut(|registry| {
                registry
                    .pane_mut(key)
                    .expect("incoming pane disappeared")
                    .insert_flags(PaneFlags::REDRAW)
            });
            core.with_registry_mut(|registry| {
                let window = registry
                    .window_mut(window_key)
                    .expect("incoming pane window disappeared");
                window.bump_redraw_scene_generation();
            });
        }
        if let Some(active) = active {
            core.with_registry_mut(|registry| {
                registry
                    .pane_mut(active)
                    .expect("active pane disappeared")
                    .redraw_active_style()
            });
        }
    }

    /// Updates selection after pane loss, notifying before invalidating the window scene.
    pub(crate) fn lose_pane(
        &self,
        window_key: WindowKey,
        pane_key: PaneKey,
        previous_key: Option<PaneKey>,
        next_key: Option<PaneKey>,
    ) {
        let core = self.core;
        core.with_registry(|registry| {
            let window = registry
                .window_storage(window_key)
                .expect("lost pane window disappeared");
            let pane = registry
                .pane(pane_key)
                .expect("lost pane disappeared");
            crate::log_debug!(
                "window_lost_pane: @{} pane %{}",
                window
                    .id()
                    .get(),
                pane.id()
                    .get()
            );
        });
        if core
            .server_state()
            .marked_pane()
            .pane_key()
            == Some(pane_key)
        {
            core.server_state()
                .clear_marked();
        }
        let active = core.with_registry_mut(|registry| {
            PaneRecordsMut::new(registry).lose_pane(window_key, pane_key, previous_key, next_key)
        });
        if let Some(active) = active {
            window_fire_pane_changed(core, window_key, active, Some(pane_key));
            self.update_focus(Some(window_key));
        }
        core.with_registry_mut(|registry| {
            let window = registry
                .window_mut(window_key)
                .expect("lost pane window disappeared");
            window.bump_redraw_scene_generation();
        });
    }

    /// Commits selection and history before focus, redraw and optional pane-change notification.
    pub(crate) fn set_active_pane(&self, window_key: WindowKey, pane_key: PaneKey, notify: bool) -> bool {
        let core = self.core;
        let selection = core.with_registry(|registry| {
            let window = registry
                .window(window_key)
                .expect("selected window disappeared");
            let pane = registry
                .pane(pane_key)
                .expect("selected pane disappeared");
            crate::log_debug!(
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
        });
        let Some(unzoom) = selection else { return false };
        if unzoom {
            self.unzoom(window_key, true);
        }
        let previous_key = core.with_registry_mut(|registry| {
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
        });
        if core
            .options(OptionOwner::Global)
            .number(b"focus-events")
            != 0
        {
            core.panes()
                .update_focus(previous_key);
            core.panes()
                .update_focus(Some(pane_key));
        }
        self.update_offset(window_key);
        crate::app::server_actions::ServerActions::new(core).redraw_window(window_key);
        if notify {
            window_fire_pane_changed(core, window_key, pane_key, previous_key);
        }
        true
    }

    /// Saves the shared layout and expands the target while retaining float-over-zoom panes.
    pub(crate) fn zoom(&self, pane_key: PaneKey) -> bool {
        let core = self.core;
        let selection = core.with_registry(|registry| {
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
        });
        let Some((window_key, select)) = selection else {
            return false;
        };
        if select {
            self.set_active_pane(window_key, pane_key, true);
        }
        let panes = core.with_registry_mut(|registry| {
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
        });
        layout_init(core, window_key, pane_key);
        for key in panes {
            let geometry = core.with_registry(|registry| {
                let pane = registry
                    .pane(key)
                    .expect("ordered pane disappeared");
                let window = registry
                    .window_storage(window_key)
                    .expect("zoom window disappeared");
                let saved = pane.saved_layout_cell()?;
                (key != pane_key
                    && pane
                        .flags()
                        .contains(PaneFlags::FLOATOVERZOOM)
                    && window
                        .layout()
                        .is_floating(saved))
                .then(|| {
                    window
                        .layout()
                        .geometry(saved)
                })
            });
            let Some(geometry) = geometry else { continue };
            let cell = core.with_registry_mut(|registry| {
                let anchor = registry
                    .pane(pane_key)
                    .expect("zoom pane disappeared")
                    .layout_cell();
                let window = registry
                    .window_mut(window_key)
                    .expect("zoom window disappeared");
                layout_floating_pane(window, anchor, geometry)
            });
            layout_assign_pane(core, window_key, cell, key, false);
        }
        let move_back = core.with_registry(|registry| {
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
        if move_back {
            core.with_registry_mut(|registry| {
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
        core.with_registry_mut(|registry| {
            registry
                .window_mut(window_key)
                .expect("zoom window disappeared")
                .set_zoomed(true);
        });
        let notification = Notification::WindowZoomed(NotificationData::for_window(core, window_key));
        core.events()
            .fire(notification);
        let notification = Notification::WindowLayoutChanged(NotificationData::for_window(core, window_key));
        core.events()
            .fire(notification);
        core.with_registry_mut(|registry| {
            registry
                .window_mut(window_key)
                .expect("zoom window disappeared")
                .bump_redraw_scene_generation()
        });
        true
    }

    /// Restores saved pane cells and floating geometry before optional unzoom/layout notifications.
    pub(crate) fn unzoom(&self, window_key: WindowKey, notify: bool) -> bool {
        let core = self.core;
        let zoomed = core.with_registry(|registry| {
            let window = registry
                .window(window_key)
                .expect("zoom window disappeared");
            window
                .flags()
                .contains(WindowFlags::ZOOMED)
        });
        if !zoomed {
            return false;
        }
        let (panes, zoomed) = core.with_registry_mut(|registry| {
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
                } else if pane
                    .flags()
                    .contains(PaneFlags::FLOATOVERZOOM)
                    && let (Some(saved), Some(current)) = (pane.saved_layout_cell(), pane.layout_cell())
                {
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
            }
            registry
                .window_mut(window_key)
                .expect("zoom window disappeared")
                .set_zoomed(false);
            (panes, zoomed)
        });
        let detached_panes = core.with_registry_mut(|registry| {
            registry
                .window_mut(window_key)
                .expect("zoom window disappeared")
                .remove_layout(false)
        });
        LayoutTree::clear_pane_cells(core, &detached_panes);
        core.with_registry_mut(|registry| {
            let window = registry
                .window_mut(window_key)
                .expect("zoom window disappeared");
            window.restore_zoom_layout_root();
            for key in panes {
                registry
                    .pane_mut(key)
                    .expect("ordered pane disappeared")
                    .restore_layout_cell();
            }
        });
        if let Some(zoomed) = zoomed {
            let (floating, active) = core.with_registry(|registry| {
                let window = registry
                    .window_storage(window_key)
                    .expect("zoom window disappeared");
                let pane = registry
                    .pane(zoomed)
                    .expect("zoom pane disappeared");
                (pane.is_floating(window.layout()), window.active_key() == Some(zoomed))
            });
            if floating && active {
                core.with_registry_mut(|registry| {
                    registry
                        .window_mut(window_key)
                        .expect("zoom window disappeared")
                        .move_pane_in_z_order(zoomed, 0);
                });
            } else if floating {
                core.with_registry_mut(|registry| {
                    WindowRegistryMut::new(registry).move_floating_pane_back(window_key, zoomed);
                });
            }
        }
        layout_fix_panes(core, window_key, None);
        if notify {
            let notification = Notification::WindowUnzoomed(NotificationData::for_window(core, window_key));
            core.events()
                .fire(notification);
            let notification = Notification::WindowLayoutChanged(NotificationData::for_window(core, window_key));
            core.events()
                .fire(notification);
        }
        core.with_registry_mut(|registry| {
            registry
                .window_mut(window_key)
                .expect("zoom window disappeared")
                .bump_redraw_scene_generation()
        });
        true
    }

    /// Returns the pane whose layout is saved by the current zoom.
    pub(crate) fn zoomed_pane(&self, key: WindowKey) -> Option<PaneKey> {
        self.core
            .with_registry(|registry| {
                registry
                    .window_storage(key)
                    .expect("zoom window disappeared")
                    .zoomed_pane(registry)
            })
    }

    /// Whether the active pane is a floating overlay above the current zoom.
    pub(crate) fn active_pane_is_over_zoom(&self, key: WindowKey) -> bool {
        self.core
            .with_registry(|registry| {
                registry
                    .window_storage(key)
                    .expect("zoom window disappeared")
                    .active_pane_is_over_zoom(registry)
            })
    }

    /// Records the requested zoom restoration target before temporarily unzooming.
    pub(crate) fn push_zoom(&self, window_key: WindowKey, always: bool, flag: bool) -> bool {
        self.core
            .with_registry_mut(|registry| {
                let window = registry
                    .window(window_key)
                    .expect("zoom window disappeared");
                let target = window.zoomed_pane(registry);
                crate::log_debug!(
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
        self.unzoom(window_key, true)
    }

    /// Restores a saved zoom, preferring a selected non-overlay pane that is still present.
    pub(crate) fn pop_zoom(&self, window_key: WindowKey) -> bool {
        let target = self
            .core
            .with_registry_mut(|registry| {
                let window = registry
                    .window(window_key)
                    .expect("zoom window disappeared");
                crate::log_debug!(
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
            });
        match target {
            Some(target) => self.zoom(target),
            None => false,
        }
    }

    /// Removes membership before requesting the pane's reentrant teardown.
    pub(crate) fn remove_pane(&self, window_key: WindowKey, key: PaneKey) {
        let core = self.core;
        let (previous, next) = core.with_registry(|registry| {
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
        });
        self.lose_pane(window_key, key, previous, next);
        core.with_registry_mut(|registry| {
            let window = registry
                .window_mut(window_key)
                .expect("removed pane window disappeared");
            window.remove_pane_order(key);
            window.bump_redraw_scene_generation();
        });
        core.panes()
            .destroy_pane(key);
    }

    /// Tears panes down in index order, keeping remaining membership visible to callbacks.
    pub(crate) fn destroy_panes(&self, key: WindowKey) {
        let core = self.core;
        core.with_registry_mut(|registry| {
            let window = registry
                .window_mut(key)
                .expect("window disappeared");
            window
                .last_panes_mut()
                .clear();
        });
        let panes = core.with_registry(|registry| {
            let window = registry
                .window(key)
                .expect("window disappeared");
            window
                .pane_keys()
                .collect::<Vec<_>>()
        });
        for pane_key in panes {
            core.with_registry_mut(|registry| {
                registry
                    .window_mut(key)
                    .expect("window disappeared")
                    .remove_pane_order(pane_key);
            });
            core.panes()
                .destroy_pane(pane_key);
        }
    }

    pub(super) fn destroy_window(&self, key: WindowKey) {
        let core = self.core;
        let (id, references) = core.with_registry(|registry| {
            let references = WindowRegistry::new(registry).window_references(key);
            let window = registry
                .window(key)
                .expect("destroyed window disappeared");
            if window
                .pending_lifecycle()
                .is_some()
            {
                crate::fatalx!("destroying window with pending lifecycle");
            }
            (window.id(), references)
        });
        crate::log_debug!("window @{} destroyed ({} references)", id.get(), references);
        self.unzoom(key, false);
        core.with_registry_mut(|registry| registry.detach_window_index(key));
        // Layout teardown re-enters the registry; finish it before menu callbacks and pane destruction.
        let detached_panes = core.with_registry_mut(|registry| {
            registry
                .window_mut(key)
                .expect("destroyed window disappeared")
                .remove_layout(false)
        });
        LayoutTree::clear_pane_cells(core, &detached_panes);
        core.with_registry_mut(|registry| {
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
        let menu = core.with_registry_mut(|registry| {
            registry
                .window_mut(key)?
                .menu_mut()
                .take()
        });
        // Menu cancellation may re-enter the registry, before pane destruction.
        drop(menu);
        self.destroy_panes(key);
        core.remove_deadline_owner(DeadlineOwner::Window(key));
        core.with_registry_mut(|registry| {
            registry
                .window_mut(key)
                .expect("destroyed window disappeared")
                .mark_destroyed()
        });
        self.reclaim_window_storage(key);
    }

    /// Resolves tmux's named coordinate targets before applying modal and z-order hit testing.
    pub(crate) fn find_string(&self, window: WindowKey, value: &[u8]) -> Option<PaneKey> {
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
        let value = crate::platform::bytes::c_string_bytes(value);
        let (_, target) = TARGETS
            .iter()
            .find(|(name, _)| value.eq_ignore_ascii_case(name))?;
        let status = self
            .core
            .window_pane_status(window);
        let (x, y) = self
            .core
            .with_registry(|registry| {
                registry
                    .window_storage(window)
                    .expect("target window is live")
                    .target_coordinates(*target, status)
            });
        self.pane_at(window, x, y)
    }

    /// Inherited option reads run outside the registry; modal panes and z-order retain hit-test priority.
    pub(crate) fn pane_at(&self, window: WindowKey, x: u32, y: u32) -> Option<PaneKey> {
        let core = self.core;
        let status = core.window_pane_status(window);
        let (modal, panes) = core.with_registry(|registry| {
            let window = registry
                .window_storage(window)
                .expect("selected window disappeared");
            let panes: smallvec::SmallVec<[PaneKey; 8]> = window
                .z_order_keys()
                .collect();
            (window.modal_key(), panes)
        });
        if let Some(modal) = modal {
            return self
                .pane_contains(modal, x, y, false)
                .then_some(modal);
        }
        if status == PaneStatus::Top {
            // A top status line wins over the bottom border of the pane above it.
            for &pane_key in &panes {
                let on_status = core.with_registry(|registry| {
                    let pane = registry
                        .pane(pane_key)
                        .expect("ordered pane disappeared");
                    let window = registry
                        .window_storage(window)
                        .expect("selected window disappeared");
                    let geometry = pane.full_geometry(window, registry);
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
            .find(|&pane| self.pane_contains(pane, x, y, status == PaneStatus::Top))
    }

    /// Tests visible full pane geometry, including the requested top-status hit area.
    pub(crate) fn pane_contains(&self, key: PaneKey, x: u32, y: u32, top_status: bool) -> bool {
        let (geometry, floating, visible) = self
            .core
            .with_registry(|registry| {
                let pane = registry
                    .pane(key)
                    .expect("selected pane disappeared");
                let window = registry
                    .window_storage(
                        pane.window_key()
                            .expect("pane has no window"),
                    )
                    .expect("pane window disappeared");
                (
                    pane.full_geometry(window, registry),
                    pane.is_floating(window.layout()),
                    pane.is_visible(window),
                )
            });
        if !visible {
            return false;
        }
        let lines = if floating {
            self.core
                .panes()
                .pane_border_lines(key)
        } else {
            PaneBorderLines::PANE_LINES_NONE
        };
        geometry.contains(x, y, floating, lines, top_status)
    }

    /// Finds the directional neighbor using the window's inherited border-status policy.
    pub(crate) fn adjacent_pane(&self, key: PaneKey, direction: Direction) -> Option<PaneKey> {
        let window_key = self
            .core
            .with_registry(|registry| {
                registry
                    .pane(key)
                    .expect("direction source disappeared")
                    .window_key()
                    .expect("direction source has no window")
            });
        let status = self
            .core
            .window_pane_status(window_key);
        self.core
            .with_registry(|registry| {
                let pane = registry
                    .pane(key)
                    .expect("direction source disappeared");
                let window = registry
                    .window_storage(window_key)
                    .expect("pane parent disappeared");
                window.adjacent_pane(registry, pane, direction, status)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod links {
        use super::*;
        use crate::mux::window::test_support::window_empty;

        /// A pinned empty window and a registered session link, before attaching either side.
        fn window_and_link(core: &CoreState, session: SessionKey, index: i32) -> (WindowKey, WinLinkKey) {
            core.with_registry_mut(|registry| {
                let window = registry
                    .window_registry_mut()
                    .create_window(Box::new(window_empty()));
                registry
                    .pin_window(window)
                    .unwrap();
                let link = registry
                    .winlinks_mut()
                    .add_winlink(session, index)
                    .unwrap();
                (window, link)
            })
        }

        /// Given pinned windows, when a link is attached twice, rebound and removed, then ownership balances.
        #[test]
        fn rebinding_and_removing_preserve_pins_and_reverse_links() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let session = crate::mux::session::fixtures::register_session(&core, 0, b"rebind", 0);
            let (first, link) = window_and_link(&core, session, 0);
            let (second, _) = window_and_link(&core, session, 1);

            // When
            core.windows()
                .set_link_window(link, first);
            core.windows()
                .set_link_window(link, first);
            core.with_registry(|registry| {
                assert_eq!(
                    registry
                        .window_usage(first)
                        .unwrap()
                        .links,
                    1,
                    "same-window attach is a no-op"
                );
                assert_eq!(
                    registry
                        .window(first)
                        .unwrap()
                        .winlinks(),
                    &[link]
                );
            });
            core.windows()
                .set_link_window(link, second);

            // Then
            core.with_registry(|registry| {
                assert_eq!(
                    registry
                        .window_usage(first)
                        .unwrap()
                        .links,
                    0
                );
                assert_eq!(
                    registry
                        .window_usage(first)
                        .unwrap()
                        .pins,
                    1
                );
                let first_window = registry
                    .window(first)
                    .unwrap();
                assert!(
                    first_window
                        .winlinks()
                        .is_empty()
                );
                assert_eq!(
                    registry
                        .window(second)
                        .unwrap()
                        .winlinks(),
                    &[link]
                );
                assert_eq!(
                    registry
                        .winlink(link)
                        .unwrap()
                        .window_key(),
                    Some(second)
                );
            });

            // When / Then
            core.windows()
                .remove_link(link, None);
            core.with_registry(|registry| {
                assert_eq!(
                    registry
                        .session(session)
                        .unwrap()
                        .winlink_at_index(0),
                    None
                );
                assert_eq!(
                    registry
                        .window_usage(second)
                        .unwrap()
                        .links,
                    0
                );
                assert_eq!(
                    registry
                        .window_usage(second)
                        .unwrap()
                        .pins,
                    1
                );
                let second_window = registry
                    .window(second)
                    .unwrap();
                assert!(
                    second_window
                        .winlinks()
                        .is_empty()
                );
            });
        }

        /// Given a detached map, when its link is removed, then only that map loses the index.
        #[test]
        fn detached_removal_leaves_the_session_map_untouched() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let session = crate::mux::session::fixtures::register_session(&core, 0, b"detached", 0);
            let (window, link) = window_and_link(&core, session, 3);
            core.windows()
                .set_link_window(link, window);
            let mut detached = WinLinkMap::from([(3, link)]);

            // When
            core.windows()
                .remove_link(link, Some(&mut detached));

            // Then
            assert!(detached.is_empty());
            core.with_registry(|registry| {
                assert_eq!(
                    registry
                        .session(session)
                        .unwrap()
                        .winlink_at_index(3),
                    Some(link)
                );
                assert_eq!(
                    registry
                        .window_usage(window)
                        .unwrap()
                        .links,
                    0
                );
                assert_eq!(
                    registry
                        .window_usage(window)
                        .unwrap()
                        .pins,
                    1
                );
            });
        }

        /// Given two alerted links to one window, when alerts clear, then both links keep their visited bits.
        #[test]
        fn clearing_alerts_fans_out_without_clearing_visits() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let session = crate::mux::session::fixtures::register_session(&core, 0, b"alerts", 0);
            let (window, first) = window_and_link(&core, session, 0);
            let second = core.with_registry_mut(|registry| {
                registry
                    .winlinks_mut()
                    .add_winlink(session, 1)
                    .unwrap()
            });
            for link in [first, second] {
                core.windows()
                    .set_link_window(link, window);
                core.with_registry_mut(|registry| {
                    let link = registry
                        .winlink_mut(link)
                        .unwrap();
                    link.add_alerts(WinLinkFlags::ALERTS);
                    link.mark_visited();
                });
            }

            // When
            core.windows()
                .clear_link_flags(first);

            // Then
            core.with_registry(|registry| {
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
        use super::*;
        use crate::mux::model::{ModelRegistry, WindowRemoveError};
        use crate::mux::window::test_support::window_empty;

        mod orchestration {
            use super::*;

            /// Given a retained window, when a temporary pin is released, then its original ownership remains.
            #[test]
            fn temporary_pins_balance_without_destroying_the_window() {
                // Given
                let core = crate::app::core::test_support::test_core();
                let key = core.with_registry_mut(|registry| {
                    let key = registry
                        .window_registry_mut()
                        .create_window(Box::new(window_empty()));
                    registry
                        .pin_window(key)
                        .unwrap();
                    key
                });

                // When
                core.windows()
                    .retain_window(key, b"temporary");
                core.windows()
                    .release_window(key, b"temporary");

                // Then
                core.with_registry(|registry| {
                    assert_eq!(
                        registry
                            .window_registry()
                            .window_references(key),
                        1,
                        "original pin remains"
                    );
                    assert!(
                        registry
                            .window(key)
                            .is_some(),
                        "window is still registered"
                    );
                });
            }

            /// Given a registered window, when renamed with a C-string suffix, then only bytes before NUL survive.
            #[test]
            fn renaming_truncates_at_the_c_string_boundary() {
                // Given
                let core = crate::app::core::test_support::test_core();
                let key = core.with_registry_mut(|registry| {
                    let key = registry
                        .window_registry_mut()
                        .create_window(Box::new(window_empty()));
                    registry
                        .pin_window(key)
                        .unwrap();
                    key
                });

                // When
                core.windows()
                    .set_name(key, b"new name\0ignored", false);

                // Then
                core.with_registry(|registry| {
                    assert_eq!(
                        registry
                            .window(key)
                            .unwrap()
                            .name(),
                        b"new name",
                        "renamed bytes"
                    );
                });
            }
        }

        mod link_retention {
            use super::*;

            /// Given two links and a pin, when links are released, then the window stays until the pin is gone.
            #[test]
            fn unlinking_does_not_remove_pinned_storage() {
                // Given
                let mut registry = ModelRegistry::new();
                let key = registry
                    .window_registry_mut()
                    .create_window(Box::new(window_empty()));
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
                .create_window(Box::new(window_empty()));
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
            use super::*;

            /// A split with initialized pane screens so the real layout-fix phase can resize them safely.
            fn split_with_screens(core: &CoreState) -> (WindowKey, PaneKey, PaneKey) {
                let (window, left, right) = crate::mux::layout::test_support::split_window(core, 81, 24);
                core.global_options()
                    .borrow_mut()
                    .set_default(core, crate::config::options::OptionDef::find(b"extended-keys").unwrap());
                for key in [left, right] {
                    let mut screen = Screen::default();
                    screen.init(core, 40, 24, 0);
                    core.with_registry_mut(|registry| {
                        *registry
                            .pane_mut(key)
                            .unwrap()
                            .base_mut() = screen;
                    });
                }
                layout_fix_panes(core, window, None);
                (window, left, right)
            }

            /// Given a horizontal split, when named coordinates are resolved, then pane keys follow screen geometry.
            #[test]
            fn named_targets_hit_panes_by_key() {
                // Given
                let core = crate::app::core::test_support::test_core();
                let (window, left, right) = split_with_screens(&core);

                // When / Then
                assert_eq!(
                    core.windows()
                        .find_string(window, b"top-right"),
                    Some(right)
                );
                assert_eq!(
                    core.windows()
                        .find_string(window, b"left"),
                    Some(left)
                );
                assert_eq!(
                    core.windows()
                        .find_string(window, b"middle"),
                    None
                );
                assert_eq!(
                    core.windows()
                        .find_string(window, b"TOP-RIGHT\0ignored"),
                    Some(right)
                );
            }

            /// Given a modal pane, when coordinates hit another pane, then the modal pane keeps exclusive selection.
            #[test]
            fn modal_panes_reject_hits_on_other_panes() {
                // Given
                let core = crate::app::core::test_support::test_core();
                let (window, left, _) = split_with_screens(&core);
                core.with_registry_mut(|registry| {
                    registry
                        .window_mut(window)
                        .unwrap()
                        .begin_modal(left)
                });

                // When / Then
                assert_eq!(
                    core.windows()
                        .pane_at(window, 0, 0),
                    Some(left)
                );
                assert_eq!(
                    core.windows()
                        .pane_at(window, 80, 0),
                    None
                );
            }
        }
    }

    mod respawn {
        use super::*;
        use crate::mux::model::ModelRegistry;
        use crate::mux::window::test_support::window_empty;

        mod close_requirements {
            use super::*;

            /// Given a registered pane with no endpoints, when its window begins closing, then both entry points wait.
            #[test]
            fn root_queries_follow_the_parent_barrier() {
                // Given
                let core = crate::app::core::test_support::test_core();
                let pane = test_support::pane(&core, crate::geometry::Size::default());
                let window = core.with_registry(|registry| {
                    let pane = registry
                        .pane(pane)
                        .unwrap();
                    pane.window_key()
                        .unwrap()
                });
                assert!(
                    !core
                        .panes()
                        .respawn_needs_close(pane),
                    "no pane endpoint"
                );
                assert!(
                    !core
                        .windows()
                        .respawn_needs_close(window),
                    "no window endpoint"
                );

                // When
                core.with_registry_mut(|registry| {
                    registry
                        .window_mut(window)
                        .unwrap()
                        .start_pending_lifecycle(WindowPendingLifecycle::new(window, None));
                });

                // Then
                assert!(
                    core.panes()
                        .respawn_needs_close(pane),
                    "parent barrier gates pane respawn"
                );
                assert!(
                    core.windows()
                        .respawn_needs_close(window),
                    "parent barrier gates window respawn"
                );
            }

            /// Given a pane without endpoints, when its parent starts closing, then respawn waits for that barrier.
            #[test]
            fn a_parent_barrier_requires_close_even_without_endpoints() {
                // Given
                let mut registry = ModelRegistry::new();
                let window = registry
                    .window_registry_mut()
                    .create_window(Box::new(window_empty()));
                let mut owner = Box::new(Pane::empty());
                owner.move_to_window(window);
                let pane = PaneRecordsMut::new(&mut registry).create_pane(owner);
                registry
                    .window_mut(window)
                    .unwrap()
                    .insert_pane_at(0, 0, pane);
                assert!(!PaneRecords::new(&registry).pane_respawn_needs_close(pane));
                assert!(!PaneRecords::new(&registry).window_respawn_needs_close(window));

                // When
                registry
                    .window_mut(window)
                    .unwrap()
                    .start_pending_lifecycle(WindowPendingLifecycle::new(window, None));

                // Then
                assert!(PaneRecords::new(&registry).pane_respawn_needs_close(pane));
                assert!(PaneRecords::new(&registry).window_respawn_needs_close(window));
                assert!(
                    PaneRecordsMut::new(&mut registry)
                        .take_window_respawn_close(window)
                        .is_none()
                );
            }
        }
    }

    mod creation {
        use super::*;

        /// Given inherited window options, when created, then identity, geometry and timers are initialized.
        #[test]
        fn creation_initializes_owned_state_and_registration() {
            // Given
            let core = crate::app::core::test_support::test_core();
            for name in [
                b"pane-scrollbars".as_slice(),
                b"pane-scrollbars-position",
                b"monitor-silence",
                b"monitor-activity",
            ] {
                core.global_window_options()
                    .borrow_mut()
                    .set_default(&core, crate::config::options::OptionDef::find(name).unwrap());
            }
            let expected_scrollbar = (ScrollbarMode::Off, ScrollbarPosition::Right);

            // When
            let first = core
                .windows()
                .create_window(81, 25, 0, 7);
            let second = core
                .windows()
                .create_window(40, 12, 9, 0);

            // Then
            core.with_registry(|registry| {
                let window = registry
                    .window(first)
                    .unwrap();
                assert_eq!(window.key(), Some(first), "registered key");
                assert_eq!(registry.window_key_by_id(window.id()), Some(first), "public index");
                assert_eq!(
                    window.size(),
                    Size {
                        width: 81,
                        height: 25
                    },
                    "cell dimensions"
                );
                assert_eq!(window.manual_size(), window.size(), "manual dimensions start at cell size");
                assert_eq!(
                    window.pixels(),
                    Size {
                        width: 16,
                        height: 7
                    },
                    "defaults apply per axis"
                );
                assert_eq!(window.scrollbar(), expected_scrollbar, "inherited scrollbar options");
                assert_eq!(window.last_layout(), None, "no previous layout");
                assert!(
                    window
                        .silence_deadline_order()
                        .is_some(),
                    "silence timer order"
                );
                assert!(
                    window
                        .name_deadline_order()
                        .is_some(),
                    "name timer order"
                );
                assert!(
                    window
                        .offset_deadline_order()
                        .is_some(),
                    "offset timer order"
                );
                assert!(
                    window
                        .creation_time()
                        .as_second()
                        > 0,
                    "creation timestamp"
                );
                assert!(
                    window
                        .activity_time()
                        .as_second()
                        > 0,
                    "activity timestamp"
                );
                let other = registry
                    .window(second)
                    .unwrap();
                assert_ne!(window.id(), other.id(), "distinct public IDs");
                assert_eq!(
                    other.pixels(),
                    Size {
                        width: 9,
                        height: 32
                    },
                    "vertical default"
                );
            });
        }
    }

    mod resize {
        use super::*;

        /// A registered window with explicit pixel sizes and no menu or pane callbacks.
        fn window(core: &CoreState) -> WindowKey {
            core.with_registry_mut(|registry| {
                let mut window = Box::new(test_support::window(core, Size::default()));
                window.set_pixels(Size {
                    width: 9,
                    height: 11,
                });
                WindowRegistryMut::new(registry).create_window(window)
            })
        }

        /// Given zero pixel sizes, when resized, then the upstream defaults replace them.
        #[test]
        fn zero_pixels_select_the_defaults() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let key = window(&core);
            // When
            core.windows()
                .resize(
                    key,
                    Size {
                        width: 81,
                        height: 25,
                    },
                    Some(0),
                    Some(0),
                );
            // Then
            core.with_registry(|registry| {
                let window = registry
                    .window(key)
                    .unwrap();
                assert_eq!(
                    window.size(),
                    Size {
                        width: 81,
                        height: 25
                    },
                    "requested cell dimensions"
                );
                assert_eq!(
                    window.pixels(),
                    Size {
                        width: 16,
                        height: 32
                    },
                    "default pixel dimensions"
                );
            });
        }

        /// Given existing pixel sizes, when no update is supplied, then each pixel size stays unchanged.
        #[test]
        fn absent_updates_preserve_the_pixels() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let key = window(&core);
            // When
            core.windows()
                .resize(
                    key,
                    Size {
                        width: 40,
                        height: 12,
                    },
                    None,
                    None,
                );
            // Then
            core.with_registry(|registry| {
                let window = registry
                    .window(key)
                    .unwrap();
                assert_eq!(
                    window.size(),
                    Size {
                        width: 40,
                        height: 12
                    },
                    "requested cell dimensions"
                );
                assert_eq!(
                    window.pixels(),
                    Size {
                        width: 9,
                        height: 11
                    },
                    "retained pixel dimensions"
                );
            });
        }

        /// Given independent pixel requests, when resized, then each axis follows its own request.
        #[test]
        fn pixel_axes_are_independent() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let key = window(&core);
            // When
            core.windows()
                .resize(
                    key,
                    Size {
                        width: 40,
                        height: 12,
                    },
                    Some(7),
                    None,
                );
            // Then
            core.with_registry(|registry| {
                let window = registry
                    .window(key)
                    .unwrap();
                assert_eq!(
                    window.pixels(),
                    Size {
                        width: 7,
                        height: 11
                    },
                    "only the requested axis changes"
                );
            });
        }
    }
}
