use crate::app::core::CoreState;
use crate::app::server_actions::ServerActions;
use crate::app::server_client::ClientFlags;
use crate::app::server_sessions::ServerSessions;
use crate::command::cmd_find::FindFlags;
pub use crate::command::cmd_find::FindState;
use crate::config::options::{OptionOwner, number as option_number, string as option_string};
use crate::events::{Events, Notification, NotificationData};
use crate::geometry::Size;
use crate::mux::layout::{
    LayoutResizeRules, layout_clamp_floating_panes, layout_fix_panes, layout_resize_pane, size_delta,
};
use crate::mux::model::{ClientKey, PaneKey, SessionKey, WindowKey};
use crate::mux::window::LayoutCellKind;
use crate::platform::bytes::c_string_bytes;
use crate::platform::is_c_space;
use crate::terminal::tty_keys::scan_unsigned_prefix;
use smallvec::SmallVec;
pub const WINDOW_MINIMUM: u32 = 1;
pub const WINDOW_MAXIMUM: u32 = 10000;

/// Window size policy and layout application over short root borrows.
pub(crate) struct WindowResizes<'a> {
    core: &'a CoreState,
}

impl<'a> WindowResizes<'a> {
    pub(crate) fn new(core: &'a CoreState) -> Self {
        Self {
            core,
        }
    }

    /// Applies layout geometry before projecting it onto panes, without retaining a model borrow across resize.
    pub(crate) fn resize_layout(&self, window_key: WindowKey, width: u32, height: u32) {
        let core = self.core;
        let floating_root = core.with_registry(|registry| {
            let window = registry
                .window(window_key)
                .expect("layout window must be live");
            let root = window
                .layout_root()
                .expect("layout window must have a root");
            window
                .layout()
                .kind(root)
                == LayoutCellKind::LAYOUT_WINDOWPANE
                && window
                    .layout()
                    .is_floating(root)
        });
        if !floating_root {
            let rules = LayoutResizeRules::for_window_key(core, window_key);
            core.with_registry_mut(|registry| {
                let window = registry
                    .window_mut(window_key)
                    .expect("layout window must be live");
                window
                    .layout_mut()
                    .resize_window(width, height, rules);
                window.fix_layout_offsets();
            });
        }
        layout_clamp_floating_panes(core, window_key, width, height);
        layout_fix_panes(core, window_key, None);
    }

    /// Resizes the nearest split on the requested axis to an absolute pane size.
    pub(crate) fn resize_pane_to(&self, pane_key: PaneKey, kind: LayoutCellKind, new_size: u32) {
        let core = self.core;
        let change = core.with_registry(|registry| {
            let pane = registry
                .pane(pane_key)
                .expect("layout pane must be live");
            let window_key = pane
                .window_key()
                .expect("layout pane window key");
            let window = registry
                .window_storage(window_key)
                .expect("layout window must be live");
            let tree = window.layout();
            let mut cell = pane
                .layout_cell()
                .expect("pane must have a layout cell");
            let mut parent = tree.parent(cell);
            while let Some(parent_cell) = parent {
                if tree.kind(parent_cell) == kind {
                    break;
                }
                cell = parent_cell;
                parent = tree.parent(cell);
            }
            parent?;
            let geometry = tree.geometry(cell);
            let size = if kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
                geometry.sx
            } else {
                geometry.sy
            };
            let change = if tree.is_last_tiled(cell) {
                size_delta(size, new_size)
            } else {
                size_delta(new_size, size)
            };
            Some(change)
        });
        if let Some(change) = change {
            layout_resize_pane(core, pane_key, kind, change, true);
        }
    }

    pub(crate) fn resize(
        &self,
        window_key: WindowKey,
        size: crate::geometry::Size,
        xpixel: Option<u32>,
        ypixel: Option<u32>,
    ) {
        let core = self.core;
        let old_size = core.with_registry(|registry| {
            let window = registry
                .window(window_key)
                .expect("resized window disappeared");
            window.size()
        });
        let crate::geometry::Size {
            mut width,
            mut height,
        } = size;
        width = width.clamp(WINDOW_MINIMUM, WINDOW_MAXIMUM);
        height = height.clamp(WINDOW_MINIMUM, WINDOW_MAXIMUM);
        let zoomed_pane = core
            .windows()
            .zoomed_pane(window_key);
        if zoomed_pane.is_some() {
            core.windows()
                .unzoom(window_key, true);
        }
        self.resize_layout(window_key, width, height);
        let (id, root_geometry) = core.with_registry(|registry| {
            let window = registry
                .window(window_key)
                .expect("resized window disappeared");
            let root = window
                .layout_root()
                .expect("layout window must have a root");
            (
                window.id(),
                window
                    .layout()
                    .geometry(root),
            )
        });
        if width < root_geometry.sx {
            width = root_geometry.sx;
        }
        if height < root_geometry.sy {
            height = root_geometry.sy;
        }
        core.windows()
            .resize(
                window_key,
                crate::geometry::Size {
                    width,
                    height,
                },
                xpixel,
                ypixel,
            );
        crate::log_debug!(
            "resize_window: @{} resized to {}x{}; layout {}x{}",
            id.get(),
            width,
            height,
            root_geometry.sx,
            root_geometry.sy,
        );
        let pane = core.with_registry(|registry| {
            let window = registry
                .window(window_key)
                .expect("resized window disappeared");
            zoomed_pane.filter(|key| window.has_pane(*key))
        });
        if let Some(pane) = pane {
            core.windows()
                .zoom(pane);
        }
        core.windows()
            .update_offset(window_key);
        ServerActions::new(core).redraw_window(window_key);
        Events::new(core)
            .fire(Notification::WindowLayoutChanged(NotificationData::for_window(core, window_key)));
        // Deliver the resize event after layout notification, using the committed window dimensions.
        let mut target = FindState::default();
        let mut payload = NotificationData::new();
        target.fill_from_window(core, window_key, FindFlags::empty());
        payload.set_target_keys(core, &target);
        payload.set_window_key(core, b"window", window_key);
        let size = core.with_registry(|registry| {
            registry
                .window(window_key)
                .expect("resized window must be live")
                .size()
        });
        payload.set_uint(b"width", size.width);
        payload.set_uint(b"height", size.height);
        payload.set_uint(b"old_width", old_size.width);
        payload.set_uint(b"old_height", old_size.height);
        Events::new(core).fire(Notification::WindowResized(payload));
        core.with_registry_mut(|registry| {
            if let Some(window) = registry.window_mut(window_key) {
                window.finish_resize();
            }
        });
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WindowSizePolicy {
    Largest = 0,
    Smallest = 1,
    Manual = 2,
    Latest = 3,
}

impl From<i64> for WindowSizePolicy {
    fn from(value: i64) -> Self {
        match value {
            0 => Self::Largest,
            2 => Self::Manual,
            3 => Self::Latest,
            _ => Self::Smallest,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct WindowSize {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) xpixel: u32,
    pub(crate) ypixel: u32,
}

#[derive(Clone, Copy, Debug)]
struct ClientSize {
    key: ClientKey,
    size: WindowSize,
    flags: ClientFlags,
    is_attached: bool,
    has_window: bool,
    is_eligible: bool,
    window_size: Option<(u32, u32)>,
}

impl ClientSize {
    fn is_ignored(&self, has_unflagged_client: bool) -> bool {
        !self.is_attached
            || self
                .flags
                .intersects(ClientFlags::NO_SIZE)
            || (self
                .flags
                .contains(ClientFlags::IGNORE_SIZE)
                && has_unflagged_client)
            || (self
                .flags
                .contains(ClientFlags::CONTROL)
                && !self
                    .flags
                    .intersects(ClientFlags::SIZE_CHANGED | ClientFlags::WINDOW_SIZE_CHANGED))
    }

    fn effective_size(&self) -> WindowSize {
        match self.window_size {
            Some((width, height)) if width != 0 && height != 0 => WindowSize {
                width,
                height,
                ..self.size
            },
            _ => self.size,
        }
    }
}

#[derive(Default)]
struct ClientSizes {
    clients: SmallVec<[ClientSize; 4]>,
}

impl ClientSizes {
    fn capture(
        &mut self,
        core: &CoreState,
        session_key: Option<SessionKey>,
        window_key: Option<WindowKey>,
        current_only: bool,
    ) {
        self.clients
            .clear();
        let default_status_lines = option_number(core, OptionOwner::GlobalSession, b"status") as u32;
        core.with_registry(|registry| {
            let window = window_key.and_then(|key| registry.window(key));
            for key in registry.client_keys() {
                let client = registry
                    .client(key)
                    .expect("active client is registered");
                let session = registry.client_session(key);
                let has_window = match (session, window_key) {
                    (Some(session), Some(window)) => registry
                        .session_records()
                        .has_window(
                            session
                                .key()
                                .expect("attached session is registered"),
                            window,
                        ),
                    _ => false,
                };
                let is_eligible = match window_key {
                    Some(window) if current_only => registry
                        .client_current_window(key)
                        .is_some_and(|current| current.key() == Some(window)),
                    Some(_) if session_key.is_none() => {
                        has_window
                            && session.is_some_and(|session| {
                                session
                                    .current_key()
                                    .is_some()
                            })
                    }
                    Some(_) => has_window,
                    None => client.session_key() == session_key,
                };
                let status_lines = if client
                    .flags()
                    .intersects(ClientFlags::STATUS_OFF | ClientFlags::CONTROL)
                {
                    0
                } else {
                    session.map_or(default_status_lines, |session| session.status_lines())
                };
                let window_size = match (window, client.control_state()) {
                    (Some(window), Some(control)) => control
                        .window_size(window.id())
                        .map(|size| (size.width, size.height)),
                    _ => None,
                };
                let size = client
                    .tty()
                    .size();
                let cell_pixels = client
                    .tty()
                    .cell_pixels();
                self.clients
                    .push(ClientSize {
                        key,
                        size: WindowSize {
                            width: size.width,
                            // A terminal size reply can be shorter than its status lines.
                            height: size
                                .height
                                .wrapping_sub(status_lines),
                            xpixel: cell_pixels.width,
                            ypixel: cell_pixels.height,
                        },
                        flags: client.flags(),
                        is_attached: session.is_some(),
                        has_window,
                        is_eligible,
                        window_size,
                    });
            }
        });
    }

    fn has_unflagged_client(&self) -> bool {
        self.clients
            .iter()
            .any(|client| {
                client.is_attached
                    && !client
                        .flags
                        .intersects(ClientFlags::NO_SIZE | ClientFlags::IGNORE_SIZE)
            })
    }

    fn calculate(
        &self,
        policy: WindowSizePolicy,
        preferred: Option<ClientKey>,
        latest: Option<ClientKey>,
        manual: Option<(u32, u32)>,
    ) -> (WindowSize, bool) {
        let initial = match (policy, manual) {
            (WindowSizePolicy::Largest, _) => (0, 0),
            (WindowSizePolicy::Manual, Some(size)) => size,
            _ => (u32::MAX, u32::MAX),
        };
        let mut size = WindowSize {
            width: initial.0,
            height: initial.1,
            ..WindowSize::default()
        };
        let has_unflagged_client = self.has_unflagged_client();
        let attached_clients = self
            .clients
            .iter()
            .filter(|client| client.has_window && !client.is_ignored(has_unflagged_client));
        let has_multiple_clients = attached_clients
            .take(2)
            .count()
            > 1;
        let accepted = |client: &&ClientSize| {
            Some(client.key) == preferred || (!client.is_ignored(has_unflagged_client) && client.is_eligible)
        };

        if policy != WindowSizePolicy::Manual {
            for client in self
                .clients
                .iter()
                .filter(accepted)
            {
                if policy == WindowSizePolicy::Latest && has_multiple_clients && Some(client.key) != latest {
                    continue;
                }
                let client_size = client.effective_size();
                if policy == WindowSizePolicy::Largest {
                    size.width = size
                        .width
                        .max(client_size.width);
                    size.height = size
                        .height
                        .max(client_size.height);
                } else {
                    size.width = size
                        .width
                        .min(client_size.width);
                    size.height = size
                        .height
                        .min(client_size.height);
                }
                // tmux selects the pixel pair together, not independent maxima.
                if client_size.xpixel > size.xpixel && client_size.ypixel > size.ypixel {
                    size.xpixel = client_size.xpixel;
                    size.ypixel = client_size.ypixel;
                }
            }
        }

        // Per-window control limits also constrain manual and non-latest clients.
        for client in self
            .clients
            .iter()
            .filter(accepted)
        {
            if !client
                .flags
                .contains(ClientFlags::WINDOW_SIZE_CHANGED)
            {
                continue;
            }
            if let Some((width, height)) = client.window_size {
                if width != 0 {
                    size.width = size
                        .width
                        .min(width);
                }
                if height != 0 {
                    size.height = size
                        .height
                        .min(height);
                }
            }
        }
        let found = match policy {
            WindowSizePolicy::Manual => manual.is_some(),
            WindowSizePolicy::Largest => size.width != 0 && size.height != 0,
            _ => size.width != u32::MAX && size.height != u32::MAX,
        };
        (size, found)
    }
}
/// Reads the default-size `%ux%u` contract, including signs, overflow and ignored trailing bytes.
pub(crate) fn parse_window_size(value: &[u8]) -> Option<crate::geometry::Size> {
    let value = c_string_bytes(value);
    let separator = value
        .iter()
        .position(|byte| *byte == b'x')?;
    let (width, height) = value.split_at(separator);
    let start = width
        .iter()
        .position(|byte| !is_c_space(*byte))?;
    let digits = match &width[start..] {
        [b'+' | b'-', digits @ ..] => digits,
        digits => digits,
    };
    // The literal x must immediately follow the width's last digit; only the height may have a tail.
    if digits.is_empty()
        || !digits
            .iter()
            .all(u8::is_ascii_digit)
    {
        return None;
    }
    Some(crate::geometry::Size {
        width: scan_unsigned_prefix(width)?,
        height: scan_unsigned_prefix(&height[1..])?,
    })
}

pub(crate) fn default_window_size(
    core: &CoreState,
    client_key: Option<ClientKey>,
    session_key: SessionKey,
    window_key: Option<WindowKey>,
    policy: Option<WindowSizePolicy>,
) -> WindowSize {
    let (latest, manual) =
        core.with_registry(|registry| match window_key.and_then(|key| registry.window(key)) {
            Some(window) => {
                let manual = window.manual_size();
                (window.latest_client(), Some((manual.width, manual.height)))
            }
            None => (None, None),
        });
    let policy = policy.unwrap_or_else(|| {
        WindowSizePolicy::from(option_number(core, OptionOwner::GlobalWindow, b"window-size"))
    });
    let mut clients = ClientSizes::default();
    clients.capture(core, Some(session_key), window_key, false);
    let preferred = clients
        .clients
        .iter()
        .find(|client| Some(client.key) == client_key);
    let latest_size = if policy == WindowSizePolicy::Latest {
        preferred
            .filter(|client| !client.is_ignored(clients.has_unflagged_client()))
            .map(|client| client.size)
    } else {
        None
    };
    let preferred_key = preferred
        .filter(|client| {
            !client
                .flags
                .contains(ClientFlags::CONTROL)
        })
        .map(|client| client.key);
    let (mut size, found) = match latest_size {
        Some(size) => (size, true),
        None => clients.calculate(policy, preferred_key, latest, manual),
    };
    if !found {
        let value = option_string(core, OptionOwner::Session(session_key), b"default-size");
        let default_size = match parse_window_size(&value) {
            Some(size) => size,
            None => crate::geometry::Size {
                width: 80,
                height: 24,
            },
        };
        size.width = default_size.width;
        size.height = default_size.height;
    }
    size.width = size
        .width
        .clamp(WINDOW_MINIMUM, WINDOW_MAXIMUM);
    size.height = size
        .height
        .clamp(WINDOW_MINIMUM, WINDOW_MAXIMUM);
    crate::log_debug!("default_window_size: resulting size is {}x{}", size.width, size.height);
    size
}
impl WindowResizes<'_> {
    pub(crate) fn recalculate(&self, key: WindowKey, now: bool) {
        self.recalculate_with_clients(key, now, &mut ClientSizes::default());
    }

    fn recalculate_with_clients(&self, key: WindowKey, now: bool, clients: &mut ClientSizes) {
        let core = self.core;
        let snapshot = core.with_registry(|registry| {
            let window = registry.window(key)?;
            window.active_key()?;
            let size = window.size();
            crate::log_debug!(
                "recalculate_size: @{} is {}x{}",
                window
                    .id()
                    .get(),
                size.width,
                size.height
            );
            let previous = window
                .pending_resize()
                .map_or(size, |(size, _)| size);
            let manual = window.manual_size();
            Some((window.id(), window.latest_client(), (manual.width, manual.height), previous))
        });
        let Some((id, latest, manual, previous_size)) = snapshot else {
            return;
        };
        let owner = OptionOwner::Window(key);
        let policy = WindowSizePolicy::from(option_number(core, owner, b"window-size"));
        let current_only = option_number(core, owner, b"aggressive-resize") != 0;
        clients.capture(core, None, Some(key), current_only);
        let (size, found) = clients.calculate(policy, None, latest, Some(manual));
        if !found
            || (!now
                && previous_size
                    == (Size {
                        width: size.width,
                        height: size.height,
                    }))
        {
            crate::log_debug!("recalculate_size: @{} no size change", id.get(),);
            core.windows()
                .update_offset(key);
            return;
        }
        crate::log_debug!("recalculate_size: @{} new size {}x{}", id.get(), size.width, size.height,);
        if now || policy == WindowSizePolicy::Manual {
            self.resize(
                key,
                crate::geometry::Size {
                    width: size.width,
                    height: size.height,
                },
                Some(size.xpixel),
                Some(size.ypixel),
            );
        } else {
            core.with_registry_mut(|registry| {
                let window = registry
                    .window_mut(key)
                    .expect("resized window disappeared");
                window.request_resize(
                    Size {
                        width: size.width,
                        height: size.height,
                    },
                    Size {
                        width: size.xpixel,
                        height: size.ypixel,
                    },
                );
            });
            core.windows()
                .update_offset(key);
        };
    }
}
impl WindowResizes<'_> {
    pub(crate) fn recalculate_all(&self, now: bool) {
        let core = self.core;
        let sessions = core.with_registry(|registry| ServerSessions::new(registry).keys());
        for key in sessions {
            core.with_registry_mut(|registry| {
                let session = registry
                    .session_mut(key)
                    .expect("resize session must be live");
                session.reset_attached();
            });
            core.status_line()
                .update_cache(key);
        }
        let clients: SmallVec<[_; 4]> = core.with_registry(|registry| {
            let mut clients = SmallVec::new();
            for key in registry.client_keys() {
                let client = registry
                    .client(key)
                    .expect("resize client must be live");
                clients.push((
                    key,
                    client.session_key(),
                    client.flags(),
                    client
                        .tty()
                        .size()
                        .height,
                ));
            }
            clients
        });
        let has_unflagged_client = clients
            .iter()
            .any(|&(_, session, flags, _)| {
                session.is_some() && !flags.intersects(ClientFlags::NO_SIZE | ClientFlags::IGNORE_SIZE)
            });
        for (key, session, flags, height) in clients {
            let Some(session_key) = session else {
                continue;
            };
            let status_lines = core.with_registry_mut(|registry| {
                let session = registry
                    .session_mut(session_key)
                    .expect("attached resize session must be live");
                if !flags.contains(ClientFlags::UNATTACHED) {
                    session.note_attached_client();
                }
                session.status_lines()
            });
            let snapshot = ClientSize {
                key,
                size: WindowSize::default(),
                flags,
                is_attached: true,
                has_window: false,
                is_eligible: false,
                window_size: None,
            };
            if !snapshot.is_ignored(has_unflagged_client) {
                core.with_registry_mut(|registry| {
                    registry
                        .client_mut(key)
                        .expect("resize client must be live")
                        .set_status_off(height <= status_lines || flags.contains(ClientFlags::CONTROL));
                });
            }
        }
        let mut clients = ClientSizes::default();
        for window_key in core
            .windows()
            .keys()
        {
            self.recalculate_with_clients(window_key, now, &mut clients);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::slots::GenerationalKey;

    mod layout_application {
        use super::*;

        /// Given a horizontal split, when its layout grows, then pane widths and offsets fill the new root.
        #[test]
        fn resizing_layout_preserves_pane_identity_and_fills_the_root() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let (window, left, right) = crate::mux::layout::test_support::split_window(&core, 81, 24);

            // When
            WindowResizes::new(&core).resize_layout(window, 101, 30);

            // Then
            core.with_registry(|registry| {
                let owner = registry
                    .window(window)
                    .unwrap();
                let tree = owner.layout();
                let root = tree.geometry(
                    owner
                        .layout_root()
                        .unwrap(),
                );
                let left_cell = registry
                    .pane(left)
                    .unwrap()
                    .layout_cell()
                    .unwrap();
                let right_cell = registry
                    .pane(right)
                    .unwrap()
                    .layout_cell()
                    .unwrap();
                let first = tree.geometry(left_cell);
                let second = tree.geometry(right_cell);
                assert_eq!((root.sx, root.sy), (101, 30));
                assert_eq!(first.sx + second.sx + 1, 101);
                assert_eq!(second.xoff, (first.sx + 1) as i32);
                assert_eq!(tree.pane_key(left_cell), Some(left));
                assert_eq!(tree.pane_key(right_cell), Some(right));
            });
        }

        /// Given an attached client, when sizes are recalculated twice, then attachment counts do not accumulate.
        #[test]
        fn recalculation_replaces_attachment_counts() {
            // Given
            let fixture = crate::terminal::input::test_support::PaneFixture::new(1);
            let core = fixture.core();

            // When / Then
            for _ in 0..2 {
                WindowResizes::new(core).recalculate_all(false);
                core.with_registry(|registry| {
                    let session = registry
                        .client_session(registry.client_keys()[0])
                        .unwrap();
                    assert_eq!(session.attached(), 1, "recalculation accumulated clients");
                });
            }
        }
    }

    mod client_snapshot {
        use super::*;
        use crate::app::server_client::test_support::register_test_client_with_flags_and_session;

        /// Given a terminal shorter than its status, when captured twice, then C's wrap and zero pixels survive.
        #[test]
        fn short_terminal_height_wraps_without_retaining_a_previous_snapshot() {
            // Given
            let fixture = crate::mux::session::tests::RegisteredSession::new(0);
            let core = fixture.core();
            let definition = crate::config::options::OptionDef::find(b"status").unwrap();
            core.global_session_options()
                .borrow_mut()
                .set_default(core, definition);
            core.with_registry_mut(|registry| {
                registry
                    .session_mut(fixture.key())
                    .unwrap()
                    .set_status_geometry(2, 0);
            });
            let key = register_test_client_with_flags_and_session(
                core,
                b"short",
                ClientFlags::empty(),
                Some(fixture.key()),
            );
            core.with_registry_mut(|registry| {
                registry
                    .client_mut(key)
                    .unwrap()
                    .tty_mut()
                    .set_size(
                        crate::geometry::Size {
                            width: 80,
                            height: 1,
                        },
                        crate::geometry::Size::default(),
                    );
            });

            // When
            let mut sizes = ClientSizes::default();
            for _ in 0..2 {
                sizes.capture(core, Some(fixture.key()), None, false);

                // Then
                assert_eq!(
                    sizes
                        .clients
                        .len(),
                    1,
                    "capture retained an old snapshot"
                );
                assert_eq!(
                    sizes.clients[0].size,
                    WindowSize {
                        width: 80,
                        height: u32::MAX,
                        xpixel: 0,
                        ypixel: 0
                    },
                    "short terminal snapshot"
                );
            }
        }

        /// Given normal and control clients, when captured, then only the normal height loses status lines.
        #[test]
        fn status_geometry_and_pixels_survive_capture() {
            // Given
            let fixture = crate::mux::session::tests::RegisteredSession::new(0);
            let core = fixture.core();
            let definition = crate::config::options::OptionDef::find(b"status").unwrap();
            core.global_session_options()
                .borrow_mut()
                .set_default(core, definition);
            core.with_registry_mut(|registry| {
                registry
                    .session_mut(fixture.key())
                    .unwrap()
                    .set_status_geometry(2, 0);
            });
            let normal = register_test_client_with_flags_and_session(
                core,
                b"normal",
                ClientFlags::empty(),
                Some(fixture.key()),
            );
            let control = register_test_client_with_flags_and_session(
                core,
                b"control",
                ClientFlags::CONTROL,
                Some(fixture.key()),
            );
            core.with_registry_mut(|registry| {
                for key in [normal, control] {
                    let tty = registry
                        .client_mut(key)
                        .unwrap()
                        .tty_mut();
                    tty.set_size(
                        crate::geometry::Size {
                            width: 120,
                            height: 40,
                        },
                        crate::geometry::Size {
                            width: 9,
                            height: 18,
                        },
                    );
                }
            });

            // When
            let mut sizes = ClientSizes::default();
            sizes.capture(core, Some(fixture.key()), None, false);

            // Then
            assert_eq!(
                sizes
                    .clients
                    .len(),
                2,
                "both clients must be captured"
            );
            for (client, key, height) in [(sizes.clients[0], normal, 38), (sizes.clients[1], control, 40)] {
                assert_eq!(client.key, key, "accept order must survive");
                assert_eq!(
                    (
                        client
                            .size
                            .width,
                        client
                            .size
                            .height,
                        client
                            .size
                            .xpixel,
                        client
                            .size
                            .ypixel
                    ),
                    (120, height, 9, 18),
                    "client {key:?}"
                );
                assert!(client.is_attached && client.is_eligible, "client {key:?} must remain eligible");
            }
        }
    }

    mod inactive_window {
        use super::*;

        /// Given a window without an active pane, when recalculated, then its pending size is untouched.
        #[test]
        fn recalculation_preserves_pending_geometry_without_an_active_pane() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let key = core.with_registry_mut(|registry| {
                let mut window = Box::new(crate::mux::window::test_support::window(
                    &core,
                    Size {
                        width: 80,
                        height: 24,
                    },
                ));
                window.request_resize(
                    Size {
                        width: 120,
                        height: 40,
                    },
                    Size::default(),
                );
                registry
                    .window_registry_mut()
                    .create_window(window)
            });

            // When
            WindowResizes::new(&core).recalculate(key, true);

            // Then
            core.with_registry(|registry| {
                let window = registry
                    .window(key)
                    .unwrap();
                assert_eq!(
                    window.size(),
                    Size {
                        width: 80,
                        height: 24
                    },
                    "live size must stay unchanged"
                );
                assert_eq!(
                    window
                        .pending_resize()
                        .map(|(size, _)| size),
                    Some(Size {
                        width: 120,
                        height: 40
                    }),
                    "pending size must stay unchanged"
                );
                assert!(
                    window
                        .flags()
                        .contains(crate::mux::window::WindowFlags::RESIZE),
                    "pending resize must remain queued"
                );
            });
        }
    }

    mod default_size {
        use super::*;

        /// Given no attached clients, when default-size is scanned, then malformed input falls back,
        /// valid prefixes keep libc's NUL/trailing-byte boundary and dimensions retain their clamps.
        #[test]
        fn fallback_keeps_scan_boundaries_and_clamps() {
            // Given
            let fixture = crate::mux::session::tests::RegisteredSession::new(0);
            let core = fixture.core();
            let definition = crate::config::options::OptionDef::find(b"status").unwrap();
            core.global_session_options()
                .borrow_mut()
                .set_default(core, definition);
            let cases: &[(&[u8], u32, u32)] = &[
                (b"invalid", 80, 24),
                (b"120x40extra", 120, 40),
                (b"90x30\0ignored", 90, 30),
                (b"0x10001", 1, 10000),
                (b"80X24", 80, 24),
                (b"", 80, 24),
                (b" \t\n\x0b\x0c\r120x40", 120, 40),
                (b"+120x +40", 120, 40),
                (b"-1x-2", 10000, 10000),
                (b"-0x+0", 1, 1),
                (b"120 x40", 80, 24),
                (b"120x", 80, 24),
                (b"120x+", 80, 24),
                (b"120x- 40", 80, 24),
                (b"+x40", 80, 24),
                (b"0x40", 1, 40),
                (b"010x020", 10, 20),
                (b"120x40\xff", 120, 40),
                (b"120\0x40", 80, 24),
                (b"120x\xff40", 80, 24),
                (b"4294967296x4294967336", 1, 40),
                (b"-4294967295x-4294967256", 1, 40),
                (b"18446744073709551615x30", 10000, 30),
                (b"-18446744073709551615x30", 1, 30),
                (b"18446744073709551616x30", 10000, 30),
                (b"-18446744073709551616x30", 10000, 30),
                (b"999999999999999999999999999999x30", 10000, 30),
            ];
            for &(text, width, height) in cases {
                core.with_registry_mut(|registry| {
                    registry
                        .session_mut(fixture.key())
                        .unwrap()
                        .options_mut()
                        .set_string(b"default-size", text, false);
                });

                // When
                let size =
                    default_window_size(core, None, fixture.key(), None, Some(WindowSizePolicy::Smallest));

                // Then
                assert_eq!(
                    (size.width, size.height, size.xpixel, size.ypixel),
                    (width, height, 0, 0),
                    "default-size {text:?}"
                );
            }
        }
    }

    fn client(slot: u32, width: u32, height: u32) -> ClientSize {
        ClientSize {
            key: ClientKey::from_parts(slot, 1).unwrap(),
            size: WindowSize {
                width,
                height,
                xpixel: 8,
                ypixel: 16,
            },
            flags: ClientFlags::empty(),
            is_attached: true,
            has_window: true,
            is_eligible: true,
            window_size: None,
        }
    }

    #[test]
    fn largest_and_smallest_compare_dimensions_independently() {
        let clients = ClientSizes {
            clients: smallvec::smallvec![client(1, 120, 24), client(2, 80, 40)],
        };
        let (largest, found) = clients.calculate(WindowSizePolicy::Largest, None, None, None);
        assert!(found);
        assert_eq!((largest.width, largest.height), (120, 40));
        let (smallest, found) = clients.calculate(WindowSizePolicy::Smallest, None, None, None);
        assert!(found);
        assert_eq!((smallest.width, smallest.height), (80, 24));
    }

    #[test]
    fn latest_uses_only_latest_unless_one_client_has_window() {
        let first = client(1, 80, 24);
        let second = client(2, 120, 40);
        let mut clients = ClientSizes {
            clients: smallvec::smallvec![first, second],
        };
        let (size, found) = clients.calculate(WindowSizePolicy::Latest, None, Some(second.key), None);
        assert!(found);
        assert_eq!((size.width, size.height), (120, 40));
        clients
            .clients
            .pop();
        let (size, found) = clients.calculate(WindowSizePolicy::Latest, None, Some(second.key), None);
        assert!(found);
        assert_eq!((size.width, size.height), (80, 24));
    }

    #[test]
    fn manual_size_is_clamped_by_control_limits_not_tty_sizes() {
        let mut control = client(1, 80, 24);
        control.flags = ClientFlags::CONTROL | ClientFlags::WINDOW_SIZE_CHANGED;
        control.window_size = Some((100, 0));
        let clients = ClientSizes {
            clients: smallvec::smallvec![control],
        };
        let (size, found) = clients.calculate(WindowSizePolicy::Manual, None, None, Some((120, 40)));
        assert!(found);
        assert_eq!((size.width, size.height, size.xpixel, size.ypixel), (100, 40, 0, 0));
        assert!(
            !clients
                .calculate(WindowSizePolicy::Manual, None, None, None)
                .1
        );
    }

    #[test]
    fn ignore_size_clients_are_used_only_without_unflagged_attached_clients() {
        let mut ignored = client(1, 60, 20);
        ignored.flags = ClientFlags::IGNORE_SIZE;
        let mut clients = ClientSizes {
            clients: smallvec::smallvec![ignored, client(2, 100, 40)],
        };
        assert_eq!(
            clients
                .calculate(WindowSizePolicy::Smallest, None, None, None)
                .0
                .width,
            100
        );
        clients.clients[1].flags = ClientFlags::NO_SIZE;
        assert_eq!(
            clients
                .calculate(WindowSizePolicy::Smallest, None, None, None)
                .0
                .width,
            60
        );
        clients.clients[1].is_attached = false;
        assert_eq!(
            clients
                .calculate(WindowSizePolicy::Smallest, None, None, None)
                .0
                .width,
            60
        );
    }

    #[test]
    fn unsized_control_clients_still_suppress_ignore_size_clients() {
        let mut ignored = client(1, 60, 20);
        ignored.flags = ClientFlags::IGNORE_SIZE;
        let mut control = client(2, 100, 40);
        control.flags = ClientFlags::CONTROL;
        let clients = ClientSizes {
            clients: smallvec::smallvec![ignored, control],
        };
        assert!(
            !clients
                .calculate(WindowSizePolicy::Smallest, None, None, None)
                .1
        );
        assert!(
            clients
                .calculate(WindowSizePolicy::Smallest, Some(ignored.key), None, None)
                .1
        );
    }

    #[test]
    fn non_latest_control_limits_and_pixel_pairs_keep_upstream_order() {
        let mut first = client(1, 80, 24);
        first.flags = ClientFlags::WINDOW_SIZE_CHANGED;
        first.window_size = Some((90, 30));
        let mut second = client(2, 120, 40);
        second
            .size
            .xpixel = 10;
        second
            .size
            .ypixel = 15;
        let clients = ClientSizes {
            clients: smallvec::smallvec![first, second],
        };
        let (size, found) = clients.calculate(WindowSizePolicy::Latest, None, Some(second.key), None);
        assert!(found);
        assert_eq!((size.width, size.height), (90, 30));
        let (size, _) = clients.calculate(WindowSizePolicy::Largest, None, None, None);
        assert_eq!((size.xpixel, size.ypixel), (8, 16));
    }
}
