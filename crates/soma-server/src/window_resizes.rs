//! Window size policy and resize use cases, ported from tmux `resize.c`.

use smallvec::SmallVec;
use soma_config::options::option_owner::OptionOwner;
use soma_events::payload::window_notifications::prepare_window_resized;
use soma_kernel::client_flags::ClientFlags;
use soma_kernel::geometry::Size;
use soma_kernel::model_key::{ClientKey, PaneKey, SessionKey, WindowKey};
use soma_kernel::option_choices::WindowSizePolicy;
use soma_kernel::target::ResolvedTarget;
use soma_mux::target_navigator::SessionChoice;
use soma_mux::window::window::{WINDOW_MAXIMUM, WINDOW_MINIMUM};
use soma_mux::window::windows::Windows;
use soma_text::c_string::c_string_bytes;
use soma_text::number::scan_unsigned_prefix;
use soma_text::utf8::bytes::is_c_space;
use soma_ui::overlay::menu;

use crate::server_actions::ServerActions;
use crate::server_borrow::ServerBorrow;
use crate::{event_dispatch, layout_fix, terminal_viewport, window_zoom};

/// Port of `window_resize()`; commits cells, clips/redraws an installed menu, then commits pixels and scene.
/// Absent pixel axes preserve their values; zero selects the per-cell default. Pane screens are unchanged.
pub(crate) fn resize_window(
    server: ServerBorrow<'_>,
    window: WindowKey,
    size: Size,
    horizontal_pixels: Option<u32>,
    vertical_pixels: Option<u32>,
) {
    // Step 1: normalize pixel updates and commit cell dimensions before clipping the menu.
    let windows = Windows::new(server.mux());
    let (horizontal_pixels, vertical_pixels) =
        windows.commit_size(window, size, horizontal_pixels, vertical_pixels);
    // Step 2: menu clipping and its full-window redraw precede the pixel-size commit.
    if menu::resize_window_menu(server.ui(), window, size) {
        ServerActions::new(server).redraw_window(window);
    }
    // Step 3: pixel dimensions are visible before scene invalidation.
    windows.commit_pixels(window, horizontal_pixels, vertical_pixels);
}

/// Window size policy and layout application over short store borrows.
/// Borrows live server inputs; client snapshots outlive registry borrows but do not
/// retain clients. Geometry commits precede pane I/O and notification effects.
pub struct WindowResizes<'a> {
    server: ServerBorrow<'a>,
}

/// Reusable, role-local buffer for a resize pass's owned client snapshots.
/// No registry references escape capture; calculation is pure and preserves accept
/// order, which matters when choosing the paired cell-pixel dimensions.
#[derive(Default)]
struct ClientSizes {
    clients: SmallVec<[ClientSize; 4]>,
}

/// Non-owning snapshot of one accepted client's geometry, flags, and window eligibility.
/// Replaces live client reads in `resize.c`; height excludes enabled status lines
/// with upstream unsigned subtraction, and control limits may constrain each axis separately.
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

/// Owned result of size selection: cell columns/rows and per-cell pixel dimensions.
/// Mirrors `clients_calculate_size()`'s outputs; zero pixels mean unknown, and
/// intermediate cell dimensions may be sentinels until the caller checks `found` or clamps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowSize {
    /// Selected number of terminal cell columns, before final clamping.
    pub width: u32,
    /// Selected number of terminal cell rows, excluding client status lines.
    pub height: u32,
    /// Horizontal pixels per terminal cell, or zero when unknown.
    pub xpixel: u32,
    /// Vertical pixels per terminal cell, or zero when unknown.
    pub ypixel: u32,
}

impl<'a> WindowResizes<'a> {
    /// Borrows server inputs without owning windows or client size snapshots.
    pub fn new(server: ServerBorrow<'a>) -> Self {
        Self {
            server,
        }
    }

    /// Applies `resize_window()` to a live window with a layout, preserving its zoomed pane.
    /// Clamps requested cell dimensions, resizes layout before window geometry,
    /// and expands to the layout's minimum if necessary. Optional pixel values
    /// preserve existing cell-pixel sizes when absent. Restores zoom, updates offsets,
    /// redraws, then fires layout-changed before resized and clears pending resize state.
    pub(crate) fn resize(&self, window_key: WindowKey, size: Size, xpixel: Option<u32>, ypixel: Option<u32>) {
        // Step 1: clamp the request and unzoom before resizing the underlying layout.
        let server = self.server;
        let input = server.mux();
        let old_size = {
            let registry = input
                .mux()
                .borrow_registry();
            let window = registry
                .window(window_key)
                .expect("resized window disappeared");
            window.size()
        };
        let mut width = size
            .width
            .clamp(WINDOW_MINIMUM, WINDOW_MAXIMUM);
        let mut height = size
            .height
            .clamp(WINDOW_MINIMUM, WINDOW_MAXIMUM);
        let zoomed_pane = Windows::new(input).zoomed_pane(window_key);
        if zoomed_pane.is_some() {
            window_zoom::unzoom(server, window_key, true);
        }
        // Step 2: resize the layout first so committed window geometry can honor its minimum size.
        layout_fix::resize_window_layout(server, window_key, width, height);
        let (id, root_geometry) = {
            let registry = input
                .mux()
                .borrow_registry();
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
        };
        if width < root_geometry.sx {
            width = root_geometry.sx;
        }
        if height < root_geometry.sy {
            height = root_geometry.sy;
        }
        resize_window(
            server,
            window_key,
            Size {
                width,
                height,
            },
            xpixel,
            ypixel,
        );
        soma_platform::log_debug!(
            "resize_window: @{} resized to {}x{}; layout {}x{}",
            id.get(),
            width,
            height,
            root_geometry.sx,
            root_geometry.sy,
        );
        // Step 3: restore zoom before publishing layout/resized, then clear the pending resize flag.
        self.restore_zoom(window_key, zoomed_pane);
        self.finish_resize(window_key, old_size);
    }

    /// Restores the saved zoom target only if it still belongs to the resized window.
    /// The membership read remains after geometry application and before zoom notifications.
    fn restore_zoom(&self, window_key: WindowKey, zoomed_pane: Option<PaneKey>) {
        let input = self
            .server
            .mux();
        let pane = {
            let registry = input
                .mux()
                .borrow_registry();
            let window = registry
                .window(window_key)
                .expect("resized window disappeared");
            zoomed_pane.filter(|key| window.has_pane(*key))
        };
        if let Some(pane) = pane {
            window_zoom::zoom(self.server, pane);
        }
    }

    /// Finishes `resize_window()` after geometry and zoom restoration, preserving notification order.
    /// Model borrows end before callbacks; observers still see the pending resize flag until both events finish.
    fn finish_resize(&self, window_key: WindowKey, old_size: Size) {
        let server = self.server;
        let input = server.mux();
        terminal_viewport::update_window(server, window_key);
        ServerActions::new(server).redraw_window(window_key);
        layout_fix::layout_changed(server, window_key);
        // Deliver the resize event after layout notification, using the committed window dimensions.
        let target = input
            .with_registry(|registry| {
                registry
                    .targets()
                    .window_target(window_key, SessionChoice::MostRecent)
            })
            .unwrap_or(ResolvedTarget::EMPTY);
        event_dispatch::fire(server, prepare_window_resized(input, window_key, target, old_size));
        {
            let mut registry = input
                .mux()
                .registry()
                .borrow_mut();
            if let Some(window) = registry.window_mut(window_key) {
                window.finish_resize();
            }
        }
    }

    /// Recomputes one window's size with a fresh snapshot buffer.
    /// Port of `recalculate_size()`; `now` applies immediately, otherwise nonmanual
    /// changes are queued. Missing windows or windows without an active pane are ignored.
    pub fn recalculate(&self, key: WindowKey, now: bool) {
        self.recalculate_with_clients(key, now, &mut ClientSizes::default());
    }

    /// Implements `recalculate_size()` while reusing the pass's snapshot allocation.
    /// Missing/inactive windows are ignored. Compares against pending geometry first;
    /// unchanged or unfound sizes update offsets only. Immediate/manual changes run
    /// resize notifications now; other changes store pending dimensions and pixels.
    fn recalculate_with_clients(&self, key: WindowKey, now: bool, clients: &mut ClientSizes) {
        let server = self.server;
        let formats = server.formats();
        let input = server.mux();
        // Step 1: ignore inactive windows and compare against pending geometry before committed geometry.
        let (id, latest, manual, previous_size) = {
            let registry = input
                .mux()
                .borrow_registry();
            let Some(window) = registry.window(key) else { return };
            if window
                .active_key()
                .is_none()
            {
                return;
            }
            let size = window.size();
            soma_platform::log_debug!(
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
            (window.id(), window.latest_client(), (manual.width, manual.height), previous)
        };
        // Step 2: capture clients only after reading this window's policy, then select a size.
        let owner = OptionOwner::Window(key);
        let policy = WindowSizePolicy::from(
            formats
                .options(owner)
                .number(b"window-size"),
        );
        let current_only = formats
            .options(owner)
            .number(b"aggressive-resize")
            != 0;
        clients.capture(server, None, Some(key), current_only);
        let (size, found) = clients.calculate(policy, None, latest, Some(manual));
        if !found
            || (!now
                && previous_size
                    == (Size {
                        width: size.width,
                        height: size.height,
                    }))
        {
            soma_platform::log_debug!("recalculate_size: @{} no size change", id.get(),);
            terminal_viewport::update_window(server, key);
            return;
        }
        soma_platform::log_debug!("recalculate_size: @{} new size {}x{}", id.get(), size.width, size.height,);
        // Step 3: manual/now changes notify immediately; deferred changes update offsets after queueing.
        if now || policy == WindowSizePolicy::Manual {
            self.resize(
                key,
                Size {
                    width: size.width,
                    height: size.height,
                },
                Some(size.xpixel),
                Some(size.ypixel),
            );
        } else {
            self.defer_resize(key, size);
        };
    }

    /// Queues cell and pixel dimensions before updating offsets outside the model borrow.
    /// Leaves live geometry and resize notifications untouched until application.
    fn defer_resize(&self, key: WindowKey, size: WindowSize) {
        let input = self
            .server
            .mux();
        {
            let mut registry = input
                .mux()
                .registry()
                .borrow_mut();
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
        }
        terminal_viewport::update_window(self.server, key);
    }

    /// Refreshes session attachment/status caches before recalculating indexed windows.
    /// Port of `recalculate_sizes_now()`; visits sessions, then accepted clients,
    /// then windows, reusing one size buffer. Updates client status-off flags before
    /// capture; `now` controls immediate versus deferred nonmanual resize effects.
    pub fn recalculate_all(&self, now: bool) {
        let inputs = self
            .server
            .clients();
        let input = self
            .server
            .mux();
        // Step 1: finish every session cache update before inspecting client status geometry.
        self.refresh_session_sizes();
        // Step 2: count attachments and set status-off in client accept order.
        let clients: SmallVec<[_; 4]> = inputs.with_clients(|clients| {
            let mut snapshots = SmallVec::new();
            for key in clients.client_keys() {
                let client = clients
                    .client(key)
                    .expect("resize client must be live");
                snapshots.push((
                    key,
                    client.session_key(),
                    client.flags(),
                    client
                        .tty()
                        .size()
                        .height,
                ));
            }
            snapshots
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
            let status_lines = {
                let mut registry = input
                    .mux()
                    .registry()
                    .borrow_mut();
                let session = registry
                    .session_mut(session_key)
                    .expect("attached resize session must be live");
                if !flags.intersects(ClientFlags::UNATTACHED) {
                    session.note_attached_client();
                }
                session.status_lines()
            };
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
                inputs.with_clients_mut(|clients| {
                    clients
                        .client_mut(key)
                        .expect("resize client must be live")
                        .set_status_off(height <= status_lines || flags.contains(ClientFlags::CONTROL));
                });
            }
        }
        // Step 3: recalculate windows with the updated caches, reusing one snapshot buffer.
        let mut clients = ClientSizes::default();
        for window_key in Windows::new(input).keys() {
            self.recalculate_with_clients(window_key, now, &mut clients);
        }
    }

    /// Resets attachment counts and refreshes each session's cached status before clients are scanned.
    fn refresh_session_sizes(&self) {
        let input = self
            .server
            .mux();
        let sessions = {
            let registry = input
                .mux()
                .borrow_registry();
            registry.session_keys()
        };
        for key in sessions {
            {
                let mut registry = input
                    .mux()
                    .registry()
                    .borrow_mut();
                let session = registry
                    .session_mut(key)
                    .expect("resize session must be live");
                session.reset_attached();
            }
            soma_ui::status::view::StatusView::new(
                self.server
                    .ui(),
            )
            .update_cache(key);
        }
    }
}

/// Reads the default-size `%ux%u` contract, including signs, overflow and ignored trailing bytes.
/// Ports the `sscanf` step in `default_window_size()` up to the first NUL; returns
/// `None` unless both unsigned conversions succeed and `x` immediately follows
/// the width digits. Does not enforce window limits.
pub fn parse_window_size(value: &[u8]) -> Option<Size> {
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
    Some(Size {
        width: scan_unsigned_prefix(width)?,
        height: scan_unsigned_prefix(&height[1..])?,
    })
}

/// Chooses initial window geometry using the `default_window_size()` contract.
/// The session must be registered. An absent policy uses the global window option;
/// a suitable preferred client wins for latest policy, otherwise snapshots select
/// the size. If no size is found, uses session `default-size` or 80x24, then clamps
/// cell dimensions. Only logs the result; does not apply layout or notify clients.
pub fn default_window_size(
    server: ServerBorrow<'_>,
    client_key: Option<ClientKey>,
    session_key: SessionKey,
    window_key: Option<WindowKey>,
    policy: Option<WindowSizePolicy>,
) -> WindowSize {
    let mux = server.mux();
    let client_inputs = server.clients();
    let (latest, manual) = {
        let registry = mux
            .mux()
            .borrow_registry();
        match window_key.and_then(|key| registry.window(key)) {
            Some(window) => {
                let manual = window.manual_size();
                (window.latest_client(), Some((manual.width, manual.height)))
            }
            None => (None, None),
        }
    };
    let policy = policy.unwrap_or_else(|| {
        WindowSizePolicy::from(
            client_inputs
                .options()
                .at(OptionOwner::GlobalWindow)
                .number(b"window-size"),
        )
    });
    let mut clients = ClientSizes::default();
    clients.capture(server, Some(session_key), window_key, false);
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
        let value = client_inputs
            .options()
            .at(OptionOwner::Session(session_key))
            .string(b"default-size");
        let default_size = match parse_window_size(&value) {
            Some(size) => size,
            None => Size {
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
    soma_platform::log_debug!("default_window_size: resulting size is {}x{}", size.width, size.height);
    size
}

impl WindowSize {
    /// Copies terminal cells and pixel pairs, subtracting status height with upstream unsigned semantics.
    fn from_terminal(size: Size, cell_pixels: Size, status_lines: u32) -> Self {
        Self {
            width: size.width,
            // A terminal size reply can be shorter than its status lines.
            height: size
                .height
                .wrapping_sub(status_lines),
            xpixel: cell_pixels.width,
            ypixel: cell_pixels.height,
        }
    }
}

impl ClientSizes {
    /// Replaces the buffer in accept order under one registry borrow, without resize effects.
    /// Captures the membership and current-window tests used by
    /// `default_window_size_skip_client()` and `recalculate_size_skip_client()`.
    /// `current_only` restricts window eligibility for aggressive resizing; status
    /// height and optional control limits are copied before the borrow ends.
    fn capture(
        &mut self,
        server: ServerBorrow<'_>,
        session_key: Option<SessionKey>,
        window_key: Option<WindowKey>,
        current_only: bool,
    ) {
        let client_inputs = server.clients();
        let control_store = server
            .control()
            .store();
        // Step 1: reset the pass buffer and read fallback status before borrowing clients.
        self.clients
            .clear();
        let default_status_lines = client_inputs
            .options()
            .at(OptionOwner::GlobalSession)
            .number(b"status") as u32;
        client_inputs.with_registry_and_clients(|models, clients| {
            let window = window_key.and_then(|key| models.window(key));
            for key in clients.client_keys() {
                let client = clients
                    .client(key)
                    .expect("active client is registered");
                let session = clients.client_session(models, key);
                // Step 2: resolve membership and current-window eligibility before geometry reads.
                let has_window = match (session, window_key) {
                    (Some(session), Some(window)) => models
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
                    Some(window) if current_only => clients
                        .client_current_window(models, key)
                        .is_some_and(|current| current.key() == Some(window)),
                    Some(_) if session_key.is_none() => {
                        has_window
                            && session
                                .and_then(|session| session.current_key())
                                .is_some()
                    }
                    Some(_) => has_window,
                    None => client.session_key() == session_key,
                };
                // Step 3: copy status, control limits and terminal geometry in their original read order.
                let status_lines = if client
                    .flags()
                    .intersects(ClientFlags::STATUS_OFF | ClientFlags::CONTROL)
                {
                    0
                } else {
                    session.map_or(default_status_lines, |session| session.status_lines())
                };
                let window_size = match (window, control_store.state(key)) {
                    (Some(window), Some(control)) => control
                        .window_size(window.id())
                        .map(|size| (size.width, size.height)),
                    _ => None,
                };
                let tty = client.tty();
                let (size, cell_pixels) = (tty.size(), tty.cell_pixels());
                self.clients
                    .push(ClientSize {
                        key,
                        size: WindowSize::from_terminal(size, cell_pixels, status_lines),
                        flags: client.flags(),
                        is_attached: session.is_some(),
                        has_window,
                        is_eligible,
                        window_size,
                    });
            }
        });
    }

    /// Tests the pass-wide condition that suppresses ignore-size clients.
    /// Mirrors `ignore_client_size()`'s scan; even an unsized control client counts
    /// if attached and lacking no-size/ignore-size flags.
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

    /// Computes `clients_calculate_size()` without borrowing or mutating live model state.
    /// A preferred key bypasses ignore/eligibility tests; latest policy uses only
    /// the latest client when multiple nonignored clients have the window. Manual
    /// policy skips TTY dimensions, but all policies apply accepted control limits.
    /// Pixels are chosen as a pair in accept order. The boolean is false when
    /// policy sentinels remain (or manual input is absent); callers must handle that case.
    fn calculate(
        &self,
        policy: WindowSizePolicy,
        preferred: Option<ClientKey>,
        latest: Option<ClientKey>,
        manual: Option<(u32, u32)>,
    ) -> (WindowSize, bool) {
        // Step 1: seed policy sentinels and count clients before selecting terminal dimensions.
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

        // Step 2: select cells and paired pixels in accept order, bypassing this pass for manual sizes.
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

        // Step 3: per-window control limits also constrain manual and non-latest clients.
        for client in self
            .clients
            .iter()
            .filter(accepted)
        {
            client.constrain_window_size(&mut size);
        }
        let found = match policy {
            WindowSizePolicy::Manual => manual.is_some(),
            WindowSizePolicy::Largest => size.width != 0 && size.height != 0,
            _ => size.width != u32::MAX && size.height != u32::MAX,
        };
        (size, found)
    }
}

impl ClientSize {
    /// Applies accepted control limits independently per axis, leaving terminal pixels unchanged.
    fn constrain_window_size(&self, size: &mut WindowSize) {
        if !self
            .flags
            .contains(ClientFlags::WINDOW_SIZE_CHANGED)
        {
            return;
        }
        let Some((width, height)) = self.window_size else {
            return;
        };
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

    /// Implements `ignore_client_size()` using the pass-wide unflagged-client result.
    /// Detached, no-size, and unsized control clients are ignored; ignore-size clients
    /// contribute only when no attached client lacks both no-size and ignore-size flags.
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

    /// Uses a control window size only when both axes are nonzero; otherwise uses the TTY snapshot.
    /// Mirrors the geometry choice in `clients_calculate_size()` and preserves cell pixels.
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures as S;

    mod resize {
        use soma_kernel::geometry::{Point, Size};
        use soma_kernel::model_key::WindowKey;
        use soma_mux::window::windows::Windows;

        use crate::server_borrow::ServerBorrow;
        use crate::test_fixtures as S;

        /// Menu clipping requests the full redraw; the menu-free path only commits geometry and scene.
        #[test]
        fn menu_resize_requests_full_redraw_and_commits_pixels_then_scene() {
            use soma_kernel::border::BoxLines;
            use soma_kernel::client_flags::ClientFlags;
            use soma_ui::overlay::menu::{Menu, MenuDisplayOptions, MenuFlags};

            use crate::test_fixtures::PaneFixture;
            use crate::window_menu::display_menu;
            use crate::window_resizes;
            for menu in [false, true] {
                let fixture = PaneFixture::new(1);
                let server = fixture
                    .fixture()
                    .borrow();
                let mux = server.mux();
                let clients = server.clients();
                let key = mux.with_registry(|registry| {
                    let pane = registry
                        .pane(fixture.pane())
                        .unwrap();
                    pane.window_key()
                        .unwrap()
                });
                let client = clients.with_clients(|clients| clients.client_keys()[0]);
                if menu {
                    display_menu(
                        server,
                        Menu::new(mux.widths(), b"menu"),
                        client,
                        MenuDisplayOptions {
                            flags: MenuFlags::empty(),
                            starting_choice: -1,
                            event: None,
                            position: Point {
                                x: 6,
                                y: 1,
                            },
                            lines: BoxLines::BOX_LINES_SINGLE,
                            styles: [None; 3],
                            target: None,
                            callback: None,
                        },
                    )
                    .unwrap();
                }
                clients.with_clients_mut(|clients| {
                    clients
                        .client_mut(client)
                        .unwrap()
                        .apply_flags(ClientFlags::empty(), ClientFlags::ALL_REDRAW)
                });
                let generation = mux.with_registry(|registry| {
                    registry
                        .window(key)
                        .unwrap()
                        .redraw_scene_generation()
                });
                let size = Size {
                    width: 10,
                    height: 2,
                };
                window_resizes::resize_window(server, key, size, Some(7), Some(13));
                clients.with_clients(|clients| {
                    assert_eq!(
                        clients
                            .client(client)
                            .unwrap()
                            .flags()
                            & ClientFlags::ALL_REDRAW,
                        if menu {
                            ClientFlags::ALL_REDRAW
                        } else {
                            ClientFlags::empty()
                        }
                    );
                });
                mux.with_registry(|registry| {
                    let window = registry
                        .window(key)
                        .unwrap();
                    assert_eq!(window.size(), size);
                    assert_eq!(
                        window.pixels(),
                        Size {
                            width: 7,
                            height: 13
                        }
                    );
                    assert_eq!(window.redraw_scene_generation(), generation + 1);
                });
                let area = server
                    .ui()
                    .with_window_ui(key, |ui| ui.menu_area())
                    .flatten();
                assert_eq!(
                    area.map(|area| area.origin),
                    if menu {
                        Some(Point {
                            x: 2,
                            y: 0,
                        })
                    } else {
                        None
                    }
                );
            }
        }

        /// A registered window with explicit pixel sizes and no menu or pane callbacks.
        fn window(server: ServerBorrow<'_>) -> WindowKey {
            let key = S::window(server, Size::default());
            Windows::new(server.mux()).commit_pixels(key, Some(9), Some(11));
            key
        }

        /// Given zero pixel sizes, when resized, then the upstream defaults replace them.
        #[test]
        fn zero_pixels_select_the_defaults() {
            use crate::window_resizes;
            // Given
            let fixture = S::ServerFixture::new();
            let server = fixture.borrow();
            let key = window(server);
            // When
            window_resizes::resize_window(
                server,
                key,
                Size {
                    width: 81,
                    height: 25,
                },
                Some(0),
                Some(0),
            );
            // Then
            server
                .mux()
                .with_registry(|registry| {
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
            use crate::window_resizes;
            // Given
            let fixture = S::ServerFixture::new();
            let server = fixture.borrow();
            let key = window(server);
            // When
            window_resizes::resize_window(
                server,
                key,
                Size {
                    width: 40,
                    height: 12,
                },
                None,
                None,
            );
            // Then
            server
                .mux()
                .with_registry(|registry| {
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
            use crate::window_resizes;
            // Given
            let fixture = S::ServerFixture::new();
            let server = fixture.borrow();
            let key = window(server);
            // When
            window_resizes::resize_window(
                server,
                key,
                Size {
                    width: 40,
                    height: 12,
                },
                Some(7),
                None,
            );
            // Then
            server
                .mux()
                .with_registry(|registry| {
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

    mod client_sizes {
        use soma_slots::slot_map::SlotMap;

        use super::super::{ClientFlags, ClientKey, ClientSize, ClientSizes, WindowSize, WindowSizePolicy};

        fn client(slot: u32, width: u32, height: u32) -> ClientSize {
            let mut keys = SlotMap::<ClientKey, ()>::new();
            let key = (0..slot)
                .map(|_| keys.insert(()))
                .last()
                .unwrap();
            ClientSize {
                key,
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

        /// Read-only clients still size windows; only a preferred key bypasses ignore and eligibility rules.
        #[test]
        fn read_only_and_preferred_clients_keep_distinct_selection_rules() {
            let mut read_only = client(1, 100, 40);
            read_only.flags = ClientFlags::READ_ONLY;
            let mut ineligible = client(2, 60, 20);
            ineligible.is_eligible = false;
            ineligible.flags = ClientFlags::IGNORE_SIZE;
            let clients = ClientSizes {
                clients: smallvec::smallvec![read_only, ineligible],
            };
            let (size, found) = clients.calculate(WindowSizePolicy::Smallest, None, None, None);
            assert!(found);
            assert_eq!((size.width, size.height), (100, 40));
            let (size, found) = clients.calculate(WindowSizePolicy::Smallest, Some(ineligible.key), None, None);
            assert!(found);
            assert_eq!((size.width, size.height), (60, 20));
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

    mod layout_application {
        use soma_config::options::option_owner::OptionOwner;
        use soma_events::event_registry::SinkKind;
        use soma_events::events::Events;
        use soma_events::payload::notification::Notification;

        use super::*;
        use crate::event_dispatch;
        use crate::event_dispatch::SinkExecutor;
        use crate::test_fixtures::PaneFixture;

        /// Resize restores zoom before final layout/resized notifications and clears pending state last.
        #[test]
        fn resize_notifications_observe_zoom_and_pending_geometry_in_order() {
            use soma_mux::window::flags::WindowFlags;

            use crate::window_zoom;

            fn observe(server: ServerBorrow<'_>, notification: &Notification) {
                let key = notification
                    .data()
                    .window_key(b"window")
                    .unwrap();
                let mux = server.mux();
                let state = mux.with_registry(|registry| {
                    let window = registry
                        .window(key)
                        .unwrap();
                    (
                        window.size(),
                        window
                            .flags()
                            .contains(WindowFlags::ZOOMED),
                        window.pending_resize(),
                    )
                });
                let value = format!("{:?}\n", (notification.name(), state));
                let globals = mux.globals();
                globals
                    .global_options()
                    .borrow_mut()
                    .set_string(b"@trace", value, true);
            }

            static SINKS: SinkExecutor = SinkExecutor::new(
                event_dispatch::control,
                observe,
                event_dispatch::hook_monitor,
                event_dispatch::wait_for,
            );
            let fixture = S::ServerFixture::with_sinks(&SINKS);
            let server = fixture.borrow();
            let mux = server.mux();
            let (window, left, _) = S::split_window(server, 81, 24);
            assert!(window_zoom::zoom(server, left));
            let requested = Size {
                width: 101,
                height: 30,
            };
            mux.with_registry_mut(|registry| {
                registry
                    .window_mut(window)
                    .unwrap()
                    .request_resize(requested, Size::default());
            });
            for name in [b"window-layout-changed".as_slice(), b"window-resized"] {
                Events::new(
                    server
                        .events()
                        .dispatch(),
                )
                .add_sink(name, SinkKind::HookEvent);
            }

            WindowResizes::new(server).resize(window, requested, None, None);

            let pending = Some((requested, Size::default()));
            let expected = [
                (
                    b"window-layout-changed".as_slice(),
                    (
                        Size {
                            width: 81,
                            height: 24,
                        },
                        false,
                        pending,
                    ),
                ),
                (b"window-layout-changed".as_slice(), (requested, true, pending)),
                (b"window-layout-changed".as_slice(), (requested, true, pending)),
                (b"window-resized".as_slice(), (requested, true, pending)),
            ];
            let expected: String = expected
                .into_iter()
                .map(|value| format!("{value:?}\n"))
                .collect();
            assert_eq!(
                server
                    .formats()
                    .options(OptionOwner::Global)
                    .string(b"@trace"),
                expected.as_bytes()
            );
            assert_eq!(Windows::new(mux).zoomed_pane(window), Some(left));
            mux.with_registry(|registry| {
                assert_eq!(
                    registry
                        .window(window)
                        .unwrap()
                        .pending_resize(),
                    None
                );
            });
        }

        /// Nonmanual recalculation queues geometry without notifying until an immediate pass applies it.
        #[test]
        fn deferred_recalculation_keeps_live_geometry_until_applied() {
            fn observe(server: ServerBorrow<'_>, _: &Notification) {
                let globals = server
                    .mux()
                    .globals();
                globals
                    .global_options()
                    .borrow_mut()
                    .set_string(b"@trace", b".", true);
            }

            static SINKS: SinkExecutor = SinkExecutor::new(
                event_dispatch::control,
                observe,
                event_dispatch::hook_monitor,
                event_dispatch::wait_for,
            );
            let fixture = S::ServerFixture::with_sinks(&SINKS);
            let server = fixture.borrow();
            let (pane, clients) = S::build_pane_scene(server, 1);
            let mux = server.mux();
            let window = mux.with_registry(|registry| {
                let pane = registry
                    .pane(pane)
                    .unwrap();
                pane.window_key()
                    .unwrap()
            });
            mux.with_registry_mut(|registry| {
                let window = registry
                    .window_mut(window)
                    .unwrap();
                window.set_active(Some(pane));
                window
                    .options_mut()
                    .set_number(b"window-size", WindowSizePolicy::Smallest as i64);
            });
            let requested = Size {
                width: 100,
                height: 40,
            };
            let pixels = Size {
                width: 9,
                height: 18,
            };
            server
                .clients()
                .with_clients_mut(|clients| {
                    let key = clients.client_keys()[0];
                    let client = clients
                        .client_mut(key)
                        .unwrap();
                    client
                        .tty_mut()
                        .set_size(requested, pixels);
                });
            let globals = mux.globals();
            globals
                .global_options()
                .borrow_mut()
                .set_string(b"@trace", b"", false);
            let options = server
                .formats()
                .options(OptionOwner::Global);
            Events::new(
                server
                    .events()
                    .dispatch(),
            )
            .add_sink(b"window-resized", SinkKind::HookEvent);
            let resizes = WindowResizes::new(server);

            for _ in 0..2 {
                resizes.recalculate(window, false);
                mux.with_registry(|registry| {
                    let window = registry
                        .window(window)
                        .unwrap();
                    assert_eq!(
                        window.size(),
                        Size {
                            width: 20,
                            height: 5
                        }
                    );
                    assert_eq!(window.pending_resize(), Some((requested, pixels)));
                });
                assert!(
                    options
                        .string(b"@trace")
                        .is_empty()
                );
            }
            resizes.recalculate(window, true);
            mux.with_registry(|registry| {
                let window = registry
                    .window(window)
                    .unwrap();
                assert_eq!(window.size(), requested);
                assert_eq!(window.pending_resize(), None);
            });
            assert_eq!(
                options
                    .string(b"@trace")
                    .len(),
                1
            );
            S::release_pane_scene(server, pane, &clients);
        }

        /// Each unattached bit independently excludes a client that still retains its session.
        #[test]
        fn recalculation_excludes_each_unattached_flag_from_session_count() {
            let fixture = PaneFixture::new(1);
            let server = fixture
                .fixture()
                .borrow();
            let (key, session) = server
                .clients()
                .with_clients(|clients| {
                    let key = clients.client_keys()[0];
                    let session = clients
                        .client(key)
                        .unwrap()
                        .session_key()
                        .unwrap();
                    (key, session)
                });
            let resizes = WindowResizes::new(server);
            resizes.recalculate_all(false);
            assert_eq!(
                server
                    .mux()
                    .with_registry(|registry| registry
                        .session(session)
                        .unwrap()
                        .attached()),
                1
            );

            let flags = [ClientFlags::SUSPENDED, ClientFlags::DEAD, ClientFlags::EXIT];
            let observed = flags.map(|flag| {
                server
                    .clients()
                    .with_clients_mut(|clients| {
                        let client = clients
                            .client_mut(key)
                            .unwrap();
                        client.apply_flags(flag, client.flags());
                    });
                resizes.recalculate_all(false);
                server
                    .mux()
                    .with_registry(|registry| {
                        registry
                            .session(session)
                            .unwrap()
                            .attached()
                    })
            });

            assert_eq!(observed, [0, 0, 0], "attachment counts for {flags:?}");
        }

        /// Session status caches precede status-off decisions, including read-only and ignored clients.
        #[test]
        fn recalculation_refreshes_status_before_capturing_client_sizes() {
            let fixture = PaneFixture::new(1);
            let server = fixture
                .fixture()
                .borrow();
            let clients = server.clients();
            let (normal, session) = clients.with_clients(|clients| {
                let key = clients.client_keys()[0];
                let client = clients
                    .client(key)
                    .unwrap();
                (
                    key,
                    client
                        .session_key()
                        .unwrap(),
                )
            });
            server
                .mux()
                .with_registry_mut(|registry| {
                    let session = registry
                        .session_mut(session)
                        .unwrap();
                    session
                        .options_mut()
                        .set_number(b"status", 2);
                });
            let cases = [
                (ClientFlags::READ_ONLY, 1, true),
                (ClientFlags::IGNORE_SIZE | ClientFlags::STATUS_OFF, 5, true),
                (ClientFlags::CONTROL | ClientFlags::SIZE_CHANGED, 5, true),
            ];
            let mut expected = vec![(normal, false)];
            for (flags, height, status_off) in cases {
                let key = fixture
                    .fixture()
                    .ui()
                    .client_with(b"status", flags, Some(session));
                clients.with_clients_mut(|clients| {
                    let client = clients
                        .client_mut(key)
                        .unwrap();
                    client
                        .tty_mut()
                        .set_size(
                            Size {
                                width: 20,
                                height,
                            },
                            Size::default(),
                        );
                });
                expected.push((key, status_off));
            }

            WindowResizes::new(server).recalculate_all(false);

            server
                .mux()
                .with_registry(|registry| {
                    let session = registry
                        .session(session)
                        .unwrap();
                    assert_eq!(session.status_lines(), 2);
                    assert_eq!(session.attached(), 4);
                });
            clients.with_clients(|clients| {
                for (key, status_off) in expected {
                    let client = clients
                        .client(key)
                        .unwrap();
                    assert_eq!(
                        client
                            .flags()
                            .contains(ClientFlags::STATUS_OFF),
                        status_off,
                        "{key:?}"
                    );
                }
            });
        }

        /// Given a horizontal split, when its layout grows, then pane widths and offsets fill the new root.
        #[test]
        fn resizing_layout_preserves_pane_identity_and_fills_the_root() {
            // Given
            let fixture = S::ServerFixture::new();
            let server = fixture.borrow();
            let (window, left, right) = S::split_window(server, 81, 24);

            // When
            layout_fix::resize_window_layout(server, window, 101, 30);

            // Then
            server
                .mux()
                .with_registry(|registry| {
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
                });
            assert_eq!(Windows::new(server.mux()).pane_at(window, 0, 0), Some(left));
            assert_eq!(Windows::new(server.mux()).pane_at(window, 100, 0), Some(right));
        }

        /// Given an attached client, when sizes are recalculated twice, then attachment counts do not accumulate.
        #[test]
        fn recalculation_replaces_attachment_counts() {
            // Given
            let fixture = PaneFixture::new(1);
            let server = fixture
                .fixture()
                .borrow();

            // When / Then
            for _ in 0..2 {
                WindowResizes::new(server).recalculate_all(false);
                server
                    .clients()
                    .with_registry_and_clients(|models, clients| {
                        let session = clients
                            .client_session(models, clients.client_keys()[0])
                            .unwrap();
                        assert_eq!(session.attached(), 1, "recalculation accumulated clients");
                    });
            }
        }
    }

    mod client_snapshot {
        use super::*;

        /// Capture distinguishes current-only resizing, session membership and a missing current link.
        #[test]
        fn window_eligibility_keeps_current_and_membership_policies_separate() {
            let fixture = S::PaneFixture::new(1);
            let server = fixture
                .fixture()
                .borrow();
            let (session, current, window) = server
                .clients()
                .with_registry_and_clients(|models, clients| {
                    let session = clients
                        .client_session(models, clients.client_keys()[0])
                        .unwrap();
                    let link = session
                        .current_key()
                        .unwrap();
                    let window = models
                        .winlink(link)
                        .unwrap()
                        .window_key();
                    (
                        session
                            .key()
                            .unwrap(),
                        link,
                        window.unwrap(),
                    )
                });
            let (other, _, _) = S::split_window(server, 81, 24);
            let mut sizes = ClientSizes::default();
            sizes.capture(server, None, Some(window), true);
            assert!(sizes.clients[0].has_window && sizes.clients[0].is_eligible);
            sizes.capture(server, None, Some(other), false);
            assert!(!sizes.clients[0].has_window && !sizes.clients[0].is_eligible);
            server
                .mux()
                .with_registry_mut(|registry| {
                    registry
                        .session_mut(session)
                        .unwrap()
                        .set_current_key(None);
                });

            sizes.capture(server, None, Some(window), false);
            assert!(sizes.clients[0].has_window && !sizes.clients[0].is_eligible);
            sizes.capture(server, Some(session), Some(window), false);
            assert!(sizes.clients[0].has_window && sizes.clients[0].is_eligible);
            sizes.capture(server, None, Some(window), true);
            assert!(!sizes.clients[0].is_eligible);

            server
                .mux()
                .with_registry_mut(|registry| {
                    registry
                        .session_mut(session)
                        .unwrap()
                        .set_current_key(Some(current));
                });
        }

        /// Given a terminal shorter than its status, when captured twice, then C's wrap and zero pixels survive.
        #[test]
        fn short_terminal_height_wraps_without_retaining_a_previous_snapshot() {
            use soma_config::options;
            // Given
            let fixture = S::RegisteredSession::new(0);
            let server = fixture
                .fixture()
                .borrow();
            let mux = server.mux();
            let definition = options::option_def::OptionDef::find(b"status").unwrap();
            let globals = mux.globals();
            globals
                .global_session_options()
                .borrow_mut()
                .set_default(definition, None);
            mux.with_registry_mut(|registry| {
                registry
                    .session_mut(fixture.key())
                    .unwrap()
                    .set_status_geometry(2, 0);
            });
            let key = fixture
                .fixture()
                .ui()
                .client_with(b"short", ClientFlags::empty(), Some(fixture.key()));
            server
                .clients()
                .with_clients_mut(|clients| {
                    clients
                        .client_mut(key)
                        .unwrap()
                        .tty_mut()
                        .set_size(
                            Size {
                                width: 80,
                                height: 1,
                            },
                            Size::default(),
                        );
                });

            // When
            let mut sizes = ClientSizes::default();
            for _ in 0..2 {
                sizes.capture(server, Some(fixture.key()), None, false);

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
            use soma_config::options;
            // Given
            let fixture = S::RegisteredSession::new(0);
            let server = fixture
                .fixture()
                .borrow();
            let mux = server.mux();
            let definition = options::option_def::OptionDef::find(b"status").unwrap();
            let globals = mux.globals();
            globals
                .global_session_options()
                .borrow_mut()
                .set_default(definition, None);
            mux.with_registry_mut(|registry| {
                registry
                    .session_mut(fixture.key())
                    .unwrap()
                    .set_status_geometry(2, 0);
            });
            let normal = fixture
                .fixture()
                .ui()
                .client_with(b"normal", ClientFlags::empty(), Some(fixture.key()));
            let control = fixture
                .fixture()
                .ui()
                .client_with(b"control", ClientFlags::CONTROL, Some(fixture.key()));
            server
                .clients()
                .with_clients_mut(|clients| {
                    for key in [normal, control] {
                        let tty = clients
                            .client_mut(key)
                            .unwrap()
                            .tty_mut();
                        tty.set_size(
                            Size {
                                width: 120,
                                height: 40,
                            },
                            Size {
                                width: 9,
                                height: 18,
                            },
                        );
                    }
                });

            // When
            let mut sizes = ClientSizes::default();
            sizes.capture(server, Some(fixture.key()), None, false);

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
            use soma_mux::window::flags::WindowFlags;
            // Given
            let fixture = S::ServerFixture::new();
            let server = fixture.borrow();
            let key = S::window(
                server,
                Size {
                    width: 80,
                    height: 24,
                },
            );
            server
                .mux()
                .with_registry_mut(|registry| {
                    registry
                        .window_mut(key)
                        .unwrap()
                        .request_resize(
                            Size {
                                width: 120,
                                height: 40,
                            },
                            Size::default(),
                        );
                });

            // When
            WindowResizes::new(server).recalculate(key, true);

            // Then
            server
                .mux()
                .with_registry(|registry| {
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
                            .contains(WindowFlags::RESIZE),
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
            use soma_config::options;
            // Given
            let fixture = S::RegisteredSession::new(0);
            let server = fixture
                .fixture()
                .borrow();
            let mux = server.mux();
            let definition = options::option_def::OptionDef::find(b"status").unwrap();
            let globals = mux.globals();
            globals
                .global_session_options()
                .borrow_mut()
                .set_default(definition, None);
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
                mux.with_registry_mut(|registry| {
                    registry
                        .session_mut(fixture.key())
                        .unwrap()
                        .options_mut()
                        .set_string(b"default-size", text, false);
                });

                // When
                let size =
                    default_window_size(server, None, fixture.key(), None, Some(WindowSizePolicy::Smallest));

                // Then
                assert_eq!(
                    (size.width, size.height, size.xpixel, size.ypixel),
                    (width, height, 0, 0),
                    "default-size {text:?}"
                );
            }
        }
    }
}
