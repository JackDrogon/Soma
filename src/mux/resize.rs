use crate::app::core::CoreState;
use crate::app::server_actions::ServerActions;
use crate::app::server_client::ClientFlags;
use crate::app::server_sessions::ServerSessions;
use crate::command::cmd_find::FindFlags;
pub use crate::command::cmd_find::FindState;
use crate::config::options::{OptionOwner, number as option_number, string as option_string};
use crate::events::{Events, Notification, NotificationData};
use crate::mux::layout::layout_resize;
use crate::mux::model::{ClientKey, SessionKey, WindowKey};
use crate::mux::window::{window_unzoom, window_zoom, window_zoomed_pane};
use crate::platform::bytes::c_string_bytes;
use crate::platform::is_c_space;
use crate::terminal::tty_keys::scan_unsigned_prefix;
use crate::ui::status::status_update_cache;
use smallvec::SmallVec;
pub const PANE_MINIMUM: i32 = 1;
pub const WINDOW_MINIMUM: i32 = PANE_MINIMUM;
pub const WINDOW_MAXIMUM: i32 = 10000;
pub const WINDOW_RESIZE: i32 = 0x20;
pub const WINDOW_SIZE_LARGEST: i32 = 0;
pub const WINDOW_SIZE_MANUAL: i32 = 2;
pub const WINDOW_SIZE_LATEST: i32 = 3;

fn resize_fire_window_resized(core: &CoreState, window_key: WindowKey, old_width: u32, old_height: u32) {
    let mut target = FindState::default();
    let mut payload = NotificationData::new();
    target.fill_from_window(core, window_key, FindFlags::empty());
    payload.set_target_keys(core, &target);
    payload.set_window_key(core, b"window", window_key);
    let (width, height) = core.with_registry(|registry| {
        let window = registry
            .window(window_key)
            .expect("resized window must be live");
        (window.sx, window.sy)
    });
    payload.set_uint(b"width", width);
    payload.set_uint(b"height", height);
    payload.set_uint(b"old_width", old_width);
    payload.set_uint(b"old_height", old_height);
    crate::events::Events::new(core).fire(Notification::WindowResized(payload));
}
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

    pub(crate) fn resize(&self, window_key: WindowKey, size: crate::geometry::Size, xpixel: i32, ypixel: i32) {
        let core = self.core;
        let (old_width, old_height) = core.with_registry(|registry| {
            let window = registry
                .window(window_key)
                .expect("resized window disappeared");
            (window.sx, window.sy)
        });
        let crate::geometry::Size {
            mut width,
            mut height,
        } = size;
        width = width.clamp(WINDOW_MINIMUM as u32, WINDOW_MAXIMUM as u32);
        height = height.clamp(WINDOW_MINIMUM as u32, WINDOW_MAXIMUM as u32);
        let zoomed_pane = window_zoomed_pane(core, window_key);
        if zoomed_pane.is_some() {
            window_unzoom(core, window_key, true);
        }
        layout_resize(core, window_key, width, height);
        let (id, root_geometry) = core.with_registry(|registry| {
            let window = registry
                .window(window_key)
                .expect("resized window disappeared");
            let root = window
                .layout_root()
                .expect("layout window must have a root");
            (
                window.id,
                window
                    .layout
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
            window_zoom(core, pane);
        }
        core.windows()
            .update_offset(window_key);
        ServerActions::new(core).redraw_window(window_key);
        Events::new(core)
            .fire(Notification::WindowLayoutChanged(NotificationData::for_window(core, window_key)));
        resize_fire_window_resized(core, window_key, old_width, old_height);
        core.with_registry_mut(|registry| {
            if let Some(window) = registry.window_mut(window_key) {
                window.flags &= !WINDOW_RESIZE;
            }
        });
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WindowSizePolicy {
    Largest,
    Smallest,
    Manual,
    Latest,
}

impl From<i32> for WindowSizePolicy {
    fn from(value: i32) -> Self {
        match value {
            WINDOW_SIZE_LARGEST => Self::Largest,
            WINDOW_SIZE_MANUAL => Self::Manual,
            WINDOW_SIZE_LATEST => Self::Latest,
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
                                .key
                                .expect("attached session is registered"),
                            window,
                        ),
                    _ => false,
                };
                let is_eligible = match window_key {
                    Some(window) if current_only => registry
                        .client_current_window(key)
                        .is_some_and(|current| current.key == Some(window)),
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
                    .flags
                    .intersects(ClientFlags::STATUS_OFF | ClientFlags::CONTROL)
                {
                    0
                } else {
                    session.map_or(default_status_lines, |session| session.statuslines)
                };
                let window_size = match (window, client.control_state()) {
                    (Some(window), Some(control)) => control
                        .window_size(window.id)
                        .map(|size| (size.width, size.height)),
                    _ => None,
                };
                self.clients
                    .push(ClientSize {
                        key,
                        size: WindowSize {
                            width: client
                                .tty
                                .width,
                            // A terminal size reply can be shorter than its status lines.
                            height: client
                                .tty
                                .height
                                .wrapping_sub(status_lines),
                            xpixel: client
                                .tty
                                .xpixel,
                            ypixel: client
                                .tty
                                .ypixel,
                        },
                        flags: client.flags,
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
    size_type: i32,
) -> WindowSize {
    let (latest, manual) =
        core.with_registry(|registry| match window_key.and_then(|key| registry.window(key)) {
            Some(window) => (window.latest, Some((window.manual_sx, window.manual_sy))),
            None => (None, None),
        });
    let policy = WindowSizePolicy::from(if size_type == -1 {
        option_number(core, OptionOwner::GlobalWindow, b"window-size") as i32
    } else {
        size_type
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
        .clamp(WINDOW_MINIMUM as u32, WINDOW_MAXIMUM as u32);
    size.height = size
        .height
        .clamp(WINDOW_MINIMUM as u32, WINDOW_MAXIMUM as u32);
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
            crate::log_debug!(
                "recalculate_size: @{} is {}x{}",
                window
                    .id
                    .get(),
                window.sx,
                window.sy
            );
            let previous = if window.flags & WINDOW_RESIZE != 0 {
                (window.new_sx, window.new_sy)
            } else {
                (window.sx, window.sy)
            };
            Some((window.id, window.latest, (window.manual_sx, window.manual_sy), previous))
        });
        let Some((id, latest, manual, previous_size)) = snapshot else {
            return;
        };
        let owner = OptionOwner::Window(key);
        let policy = WindowSizePolicy::from(option_number(core, owner, b"window-size") as i32);
        let current_only = option_number(core, owner, b"aggressive-resize") != 0;
        clients.capture(core, None, Some(key), current_only);
        let (size, found) = clients.calculate(policy, None, latest, Some(manual));
        if !found || (!now && previous_size == (size.width, size.height)) {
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
                size.xpixel as i32,
                size.ypixel as i32,
            );
        } else {
            core.with_registry_mut(|registry| {
                let window = registry
                    .window_mut(key)
                    .expect("resized window disappeared");
                window.new_sx = size.width;
                window.new_sy = size.height;
                window.new_xpixel = size.xpixel;
                window.new_ypixel = size.ypixel;
                window.flags |= WINDOW_RESIZE;
            });
            core.windows()
                .update_offset(key);
        };
    }
}
pub fn recalculate_sizes(core: &CoreState) {
    WindowResizes::new(core).recalculate_all(false);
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
                session.attached = 0;
            });
            status_update_cache(core, key);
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
                    client.flags,
                    client
                        .tty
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
                    session.attached += 1;
                }
                session.statuslines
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
                        .flags
                        .set(
                            ClientFlags::STATUS_OFF,
                            height <= status_lines || flags.contains(ClientFlags::CONTROL),
                        );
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

    mod inactive_window {
        use super::*;

        /// Given a window without an active pane, when recalculated, then its pending size is untouched.
        #[test]
        fn recalculation_preserves_pending_geometry_without_an_active_pane() {
            // Given
            let core = crate::app::core::test_core();
            let key = core.with_registry_mut(|registry| {
                let mut window = Box::new(crate::mux::window::window_empty());
                window.model = Some(core.handle());
                window.sx = 80;
                window.sy = 24;
                window.new_sx = 120;
                window.new_sy = 40;
                window.flags |= WINDOW_RESIZE;
                let key = registry
                    .window_registry_mut()
                    .create_window(window);
                key
            });

            // When
            WindowResizes::new(&core).recalculate(key, true);

            // Then
            core.with_registry(|registry| {
                let window = registry
                    .window(key)
                    .unwrap();
                assert_eq!((window.sx, window.sy), (80, 24), "live size must stay unchanged");
                assert_eq!((window.new_sx, window.new_sy), (120, 40), "pending size must stay unchanged");
                assert_ne!(window.flags & WINDOW_RESIZE, 0, "pending resize must remain queued");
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
            let core = &fixture._core;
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
                        .session_mut(fixture.key)
                        .unwrap()
                        .options
                        .set_string(b"default-size", text, false);
                });

                // When
                let size = default_window_size(core, None, fixture.key, None, 1);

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
