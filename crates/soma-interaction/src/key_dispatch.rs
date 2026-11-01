use std::ops::ControlFlow;
use std::time::Duration;

use bstr::BString;
use jiff::Timestamp;
use soma_client::client::{Client, ClientOutput};
use soma_client::client_state::ClientState;
use soma_client::client_targets::ClientTargets;
use soma_client::client_view::ClientView;
use soma_client::key_event::{KEYC_CLICK_TIMEOUT, KEYC_MOUSE_BUTTON_SHIFT, KEYC_MOUSE_LOCATION_SHIFT};
use soma_command::command_borrow::CommandBorrow;
use soma_command::queue::queues::{BindingPolicy, CommandQueues};
use soma_config::key_bindings::key_binding::KeyBinding;
use soma_config::key_bindings::key_table_ref::KeyTableRef;
use soma_config::options::option_owner::OptionOwner;
use soma_deadline::deadline_kind::DeadlineKind;
use soma_deadline::deadline_owner::DeadlineOwner;
use soma_kernel::border::PaneBorderLines;
use soma_kernel::client_flags::ClientFlags;
use soma_kernel::error;
use soma_kernel::geometry::{Point, Rect, Size};
use soma_kernel::key::key::{Key, KeyModifiers, KeyType, MouseLocation};
use soma_kernel::key_event::KeyEvent;
use soma_kernel::model_key::{ClientKey, PaneKey, SessionKey, WindowKey};
use soma_kernel::mouse::{MouseEvent, mouse_button};
use soma_kernel::mux_id::{SessionId, WindowId};
use soma_kernel::pane_id::PaneId;
use soma_kernel::queue_item::{QueueFlow, QueueItemId};
use soma_kernel::style::RangeType;
use soma_kernel::target::ResolvedTarget;
use soma_kernel::theme::ClientTheme;
use soma_mux::model_registry::ModelRegistry;
use soma_mux::mux_effects as soma_mux_mux_effects;
use soma_mux::mux_state::MuxState;
use soma_mux::options::option_views::OptionViews;
use soma_mux::session::sessions::Sessions;
use soma_mux::target_navigator::SessionChoice;
use soma_mux::window::appearance::{PaneStatus, ScrollbarPosition};
use soma_mux::window::flags::PaneFlags;
use soma_mux::window::pane::{Pane, PaneScrollbarModes};
use soma_mux::window::panes::Panes;
use soma_mux::window::window::Window;
use soma_mux::window::windows::Windows;
use soma_platform::log::log_bytes::LogBytes;
use soma_platform::log::logger::log_get_level;
use soma_server::server_actions::ServerActions;
use soma_server::window_menu::close_menu as menu_close;
use soma_server::{client_appearance, client_session, mux_effects, pane_prompt, pane_selection};
use soma_tty::client_tty::tty_command_context::TtyOutputCommand;
use soma_ui::mode::id::ModeId;
use soma_ui::mode::modes::Modes;
use soma_ui::overlay::menu::{MenuKeyInput, MenuKeyOutcome, menu_key};
use soma_ui::overlay::menu_state::MenuContinuation;
use soma_ui::prompt::prompt::PromptKeyResult;
use soma_ui::redraw::window_border::window_pane_status_get_range;
use soma_ui::status::view::StatusView;
use tokio::time::Instant;

use super::drag::{self, DragCallback};
use crate::pane_input;
use crate::pane_input::PaneKeyInput;
use crate::prompt::dispatch::{pane_key as deliver_pane_key, status_key};

/// First-stage mouse classification before status/pane hit testing. Position
/// is in terminal cells (the previous position for drag start); button retains
/// modifier bits, and `ignore` marks synthesized double-click input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MouseClassification {
    event_type: KeyType,
    position: Point,
    button: u32,
    ignore: bool,
}

/// Classifies the raw SGR/legacy report using `server_client_check_mouse()`
/// rules, updating click flags/deadlines before geometry routing. Unchanged
/// drag coordinates return `None`; initial drags use the preceding button/point.
fn classify_mouse_event(
    command: CommandBorrow<'_>,
    client: &mut Client,
    event: &KeyEvent,
) -> Option<MouseClassification> {
    // Step 1: retain the raw position and button as the ordinary press defaults.
    let mouse = &event.m;
    let buttons = mouse.button & mouse_button::BUTTON_MASK;
    let position = Point {
        x: mouse.x,
        y: mouse.y,
    };
    let mut classification = MouseClassification {
        event_type: KeyType::MouseDown,
        position,
        button: mouse.button,
        ignore: false,
    };
    // Step 2: special reports take precedence over advancing the click sequence.
    if event.key == Key::DOUBLECLICK {
        classification.event_type = KeyType::DoubleClick;
        classification.ignore = true;
        soma_platform::log_debug!("double-click at {},{}", position.x, position.y);
    } else if mouse
        .sgr_type
        .is_some()
        && mouse.sgr_button & mouse_button::DRAG != 0
        && mouse.sgr_button & mouse_button::BUTTON_MASK == 3
        || mouse
            .sgr_type
            .is_none()
            && mouse.button & mouse_button::DRAG != 0
            && buttons == 3
            && mouse.last_button & mouse_button::BUTTON_MASK == 3
    {
        classification.event_type = KeyType::MouseMove;
        classification.button = 0;
        soma_platform::log_debug!("move at {},{}", position.x, position.y);
    } else if mouse.button & mouse_button::DRAG != 0 {
        classification = classify_mouse_drag(client, mouse, classification)?;
    } else if matches!(buttons, mouse_button::WHEEL_UP | mouse_button::WHEEL_DOWN) {
        classification.event_type = if buttons == mouse_button::WHEEL_UP {
            KeyType::WheelUp
        } else {
            KeyType::WheelDown
        };
        soma_platform::log_debug!("wheel at {},{}", position.x, position.y);
    } else if buttons == 3 {
        classification.event_type = KeyType::MouseUp;
        classification.button = if mouse.sgr_type == Some(b'm') {
            mouse.sgr_button
        } else {
            mouse.last_button
        };
        soma_platform::log_debug!("up at {},{}", position.x, position.y);
    } else {
        // Step 3: only an ordinary press may update click flags and deadlines.
        classify_mouse_click(command, client, &mut classification);
    }
    Some(classification)
}

/// Uses the saved status origin for live drags and the previous report for a new drag, ignoring stationary updates.
fn classify_mouse_drag(
    client: &mut Client,
    mouse: &MouseEvent,
    mut classification: MouseClassification,
) -> Option<MouseClassification> {
    classification.event_type = KeyType::MouseDrag;
    if client
        .tty()
        .is_dragging()
    {
        if mouse.x == mouse.last_x && mouse.y == mouse.last_y {
            return None;
        }
        if client
            .tty()
            .drag_started_on_status()
        {
            classification.position = client
                .tty()
                .drag_origin();
        }
        soma_platform::log_debug!(
            "drag update at {},{}",
            classification
                .position
                .x,
            classification
                .position
                .y
        );
    } else {
        classification.position = Point {
            x: mouse.last_x,
            y: mouse.last_y,
        };
        classification.button = mouse.last_button;
        client
            .tty_mut()
            .set_drag_started_on_status(false);
        soma_platform::log_debug!("drag start at {},{}", mouse.last_x, mouse.last_y);
    }
    Some(classification)
}

/// Advances click classification only after motion, drag, wheel and release reports have been excluded.
fn classify_mouse_click(
    command: CommandBorrow<'_>,
    client: &mut Client,
    classification: &mut MouseClassification,
) {
    let deadlines = command
        .mux()
        .deadlines();
    let position = classification.position;
    let owner = DeadlineOwner::Client(
        client
            .registry_identity()
            .1,
    );
    if client
        .flags()
        .contains(ClientFlags::DOUBLE_CLICK)
    {
        deadlines.disarm(owner, DeadlineKind::ClientClick);
        client.set_click_pending(ClientFlags::TRIPLE_CLICK);
        classification.event_type = KeyType::SecondClick;
        soma_platform::log_debug!("second-click at {},{}", position.x, position.y);
    } else if client
        .flags()
        .contains(ClientFlags::TRIPLE_CLICK)
    {
        deadlines.disarm(owner, DeadlineKind::ClientClick);
        client.set_click_pending(ClientFlags::empty());
        classification.event_type = KeyType::TripleClick;
        soma_platform::log_debug!("triple-click at {},{}", position.x, position.y);
    } else {
        client.set_click_pending(ClientFlags::DOUBLE_CLICK);
        soma_platform::log_debug!("down at {},{}", position.x, position.y);
    }
}

/// Focuses the pane under a moving mouse when `focus-follows-mouse` is on and it is not already active.
/// The `MOUSEMOVE_PANE` branch of `server_client_check_mouse()`; the window is read even without a pane.
fn focus_follows_mouse(
    command: CommandBorrow<'_>,
    session: OptionOwner,
    window_key: WindowKey,
    pane_key: Option<PaneKey>,
) {
    let active_key = command
        .mux()
        .with_registry(|registry| {
            registry
                .window_storage(window_key)
                .expect("mouse window disappeared")
                .active_key()
        });
    let options = command
        .clients()
        .options()
        .at(session);
    if let Some(pane) = pane_key
        && Some(pane) != active_key
        && options.number(b"focus-follows-mouse") != 0
    {
        Windows::new(command.mux()).redraw_active_switch(window_key, pane);
        pane_selection::set_active_pane(command.server(), window_key, pane, true);
        ServerActions::new(command.server()).redraw_window_borders(window_key);
        ServerActions::new(command.server()).status_window(window_key);
    }
}

/// Client/model identity retained across mouse classification and reentrant effects.
struct MouseClientContext {
    session_key: SessionKey,
    session_id: SessionId,
    session_owner: OptionOwner,
    window_key: WindowKey,
    window_id: WindowId,
    last_pane_key: Option<PaneKey>,
}

/// Location and window-space geometry retained for click and drag bookkeeping.
struct MouseHit {
    loc: MouseLocation,
    pane: Option<PaneKey>,
    position: Point,
    slider_offset: u32,
    modal_drag: bool,
}

/// Port of `server_client_check_mouse()`: classifies a report and records its
/// public target IDs, viewport/status offsets and ignore flag before deriving
/// the binding key. Requires an attached client/current window; invalid hits
/// return UNKNOWN. May arm click timers, call drag release, kill modal panes,
/// change focus and show scrollbars, ending each borrow before reentrant effects.
fn server_client_check_mouse(command: CommandBorrow<'_>, client_key: ClientKey, event: &mut KeyEvent) -> Key {
    // Step 1: snapshot client/model identity before classification can update click state.
    let context = mouse_client_context(command, client_key, event);
    let client_view = ClientView::new(command.clients(), client_key);
    // Step 2: classify the report before writing its public target and geometry.
    let Some(classification) = client_view.update(|client| classify_mouse_event(command, client, event)) else {
        return Key::UNKNOWN;
    };
    // Step 3: resolve status ranges or pane-area hits, including hover and modal effects.
    let mouse = &mut event.m;
    let Some(hit) = mouse_location(command, client_key, &context, classification, mouse) else {
        return Key::UNKNOWN;
    };
    // Step 4: click bookkeeping observes the resolved event pane before any drag release.
    let event_type = record_mouse_click(command, client_key, classification, hit.loc, mouse);
    // Step 5: release live drags, follow pane motion, then record continuing drags and slider grabs.
    let (event_type, mut key) =
        mouse_drag_state(command, client_key, &context, event_type, classification, &hit, mouse);
    // Step 6: encode ordinary mouse keys before applying modifiers to every key.
    let button = classification.button;
    if key == Key::UNKNOWN {
        key = mouse_key(event_type, button, hit.loc);
    }
    if button & mouse_button::META != 0 {
        key |= KeyModifiers::META;
    }
    if button & mouse_button::CTRL != 0 {
        key |= KeyModifiers::CTRL;
    }
    if button & mouse_button::SHIFT != 0 {
        key |= KeyModifiers::SHIFT;
    }
    // Step 7: log only the final, modified binding key.
    if log_get_level() != 0 {
        soma_platform::log_debug!(
            "mouse key is {}",
            LogBytes::new(
                &key.name(
                    command
                        .clients()
                        .characters(),
                    true
                )
            )
        );
    }
    key
}

/// Records public mouse context, resolving status before pane-area hit testing and hover updates.
fn mouse_location(
    command: CommandBorrow<'_>,
    client_key: ClientKey,
    context: &MouseClientContext,
    classification: MouseClassification,
    mouse: &mut MouseEvent,
) -> Option<MouseHit> {
    mouse.session_id = Some(context.session_id);
    mouse.window_id = None;
    mouse.pane_id = None;
    mouse.ignore = classification.ignore;
    let status = StatusView::new(command.ui());
    mouse.status_at = status.at_line(client_key);
    mouse.status_lines = status.line_size(client_key);
    let mut hit = MouseHit {
        loc: MouseLocation::Nowhere,
        pane: None,
        position: Point {
            x: 0,
            y: 0,
        },
        slider_offset: 0,
        modal_drag: false,
    };
    let y = classification
        .position
        .y;
    if let Some(status_at) = mouse.status_at
        && y >= status_at
        // A terminal reply can make the status start wrap past the tty height.
        && y < status_at.wrapping_add(mouse.status_lines)
    {
        hit.loc = status_location(command, client_key, context.session_key, classification, status_at, mouse)?;
    }
    if hit.loc == MouseLocation::Nowhere {
        return pane_area_location(command, client_key, context, classification, mouse, hit);
    }
    server_client_update_scrollbar_hover(command, client_key, classification.event_type, -1, -1);
    Some(hit)
}

/// Resolves one status range after marking a status-origin drag; invalid targets stop routing immediately.
fn status_location(
    command: CommandBorrow<'_>,
    client_key: ClientKey,
    session_key: SessionKey,
    classification: MouseClassification,
    status_at: u32,
    mouse: &mut MouseEvent,
) -> Option<MouseLocation> {
    let mux = command.mux();
    let client_view = ClientView::new(command.clients(), client_key);
    if classification.event_type == KeyType::MouseDrag {
        client_view.update(|client| {
            let tty = client.tty_mut();
            if !tty.is_dragging() {
                tty.set_drag_started_on_status(true);
            }
        });
    }
    let position = classification.position;
    let Some(range) = client_view.read(|client| client.status_range(position.x, position.y - status_at)) else {
        return Some(MouseLocation::StatusDefault);
    };
    let loc = match range.range_type {
        RangeType::None => return None,
        RangeType::Left => {
            soma_platform::log_debug!("mouse range: left");
            MouseLocation::StatusLeft
        }
        RangeType::Right => {
            soma_platform::log_debug!("mouse range: right");
            MouseLocation::StatusRight
        }
        RangeType::Pane => {
            mux.with_registry(|registry| registry.pane_key_by_id(PaneId::new(range.range_argument)))?;
            mouse.pane_id = Some(PaneId::new(range.range_argument));
            soma_platform::log_debug!("mouse range: pane %{}", range.range_argument);
            MouseLocation::Status
        }
        RangeType::Window => {
            let window_id = mouse_status_window(command, session_key, range.range_argument)?;
            mouse.window_id = Some(window_id);
            soma_platform::log_debug!("mouse range: window {window_id}");
            MouseLocation::Status
        }
        RangeType::Session => {
            Sessions::new(mux).find_by_id(SessionId::new(range.range_argument))?;
            mouse.session_id = Some(SessionId::new(range.range_argument));
            soma_platform::log_debug!("mouse range: session ${}", range.range_argument);
            MouseLocation::Status
        }
        RangeType::User => {
            soma_platform::log_debug!("mouse range: user");
            MouseLocation::Status
        }
        RangeType::Control => {
            let control = range.range_argument;
            soma_platform::log_debug!("mouse range: control {control}");
            MouseLocation::try_from((MouseLocation::Control0 as u32) + control).expect("control ranges are 0-9")
        }
    };
    Some(loc)
}

/// Resolves a status window index under the original session, winlink and window borrow.
fn mouse_status_window(command: CommandBorrow<'_>, session_key: SessionKey, index: u32) -> Option<WindowId> {
    command
        .mux()
        .with_registry(|registry| {
            let session = registry
                .session(session_key)
                .expect("mouse session is live");
            let winlink = registry.winlink(session.winlink_at_index(index as i32)?)?;
            let window = registry
                .window(
                    winlink
                        .window_key()
                        .expect("mouse winlink window key"),
                )
                .expect("mouse window is live");
            Some(window.id())
        })
}

/// Routes slider capture before viewport/modal checks, then updates hover before selecting a pane.
fn pane_area_location(
    command: CommandBorrow<'_>,
    client_key: ClientKey,
    context: &MouseClientContext,
    classification: MouseClassification,
    mouse: &mut MouseEvent,
    mut hit: MouseHit,
) -> Option<MouseHit> {
    let mux = command.mux();
    let client_view = ClientView::new(command.clients(), client_key);
    if client_view.read(|client| {
        client
            .tty()
            .is_slider_scrolling()
    }) {
        if let Some(last_pane) = context.last_pane_key {
            hit.loc = MouseLocation::ScrollbarSlider;
            let (pane_id, window_id) = mux.with_registry(|registry| mouse_pane_ids(registry, last_pane));
            mouse.pane_id = Some(pane_id);
            mouse.window_id = Some(window_id);
        }
        return Some(hit);
    }
    hit.position = mouse_window_position(command, client_key, context.window_id, classification, mouse)?;
    if let ControlFlow::Break(()) =
        mouse_modal_location(command, client_key, context, classification.event_type, &mut hit, mouse)
    {
        return None;
    }
    let (px, py) = (
        hit.position
            .x,
        hit.position
            .y,
    );
    server_client_update_scrollbar_hover(command, client_key, classification.event_type, px as i32, py as i32);
    if !hit.modal_drag {
        hit.pane = if classification.event_type == KeyType::MouseDrag
            && context
                .last_pane_key
                .is_some()
        {
            context.last_pane_key
        } else {
            Windows::new(mux).pane_at(context.window_key, px, py)
        };
    }
    mouse_pane_hit(command, context.window_id, classification.position, &mut hit, mouse);
    Some(hit)
}

/// Applies status and viewport offsets, clearing hover before rejecting an out-of-window report.
fn mouse_window_position(
    command: CommandBorrow<'_>,
    client_key: ClientKey,
    window_id: WindowId,
    classification: MouseClassification,
    mouse: &mut MouseEvent,
) -> Option<Point> {
    let mut px = classification
        .position
        .x;
    let y = classification
        .position
        .y;
    let mut py = if mouse.status_at == Some(0) && y >= mouse.status_lines {
        y - mouse.status_lines
    } else if let Some(status_at) = mouse.bottom_status_row()
        && y >= status_at
    {
        status_at - 1
    } else {
        y
    };
    let client_view = ClientView::new(command.clients(), client_key);
    let Rect {
        origin,
        size,
    } = client_view.read(|client| {
        client
            .tty()
            .viewport()
            .area
    });
    (mouse.offset_x, mouse.offset_y) = (origin.x, origin.y);
    soma_platform::log_debug!(
        "mouse window @{} at {},{} ({}x{})",
        window_id,
        mouse.offset_x,
        mouse.offset_y,
        size.width,
        size.height,
    );
    if px > size.width || py > size.height {
        server_client_update_scrollbar_hover(command, client_key, classification.event_type, -1, -1);
        return None;
    }
    px += mouse.offset_x;
    py += mouse.offset_y;
    Some(Point {
        x: px,
        y: py,
    })
}

/// Retains drags outside a modal pane, or ends the drag before a possible close-on-click effect.
fn mouse_modal_location(
    command: CommandBorrow<'_>,
    client_key: ClientKey,
    context: &MouseClientContext,
    event_type: KeyType,
    hit: &mut MouseHit,
    mouse: &mut MouseEvent,
) -> ControlFlow<()> {
    let mux = command.mux();
    let modal_key = mux.with_registry(|registry| {
        registry
            .window_storage(context.window_key)
            .expect("mouse window disappeared")
            .modal_key()
    });
    let Some(modal_pane) = modal_key else {
        return ControlFlow::Continue(());
    };
    if Windows::new(mux).pane_contains(
        modal_pane,
        hit.position
            .x,
        hit.position
            .y,
        false,
    ) {
        return ControlFlow::Continue(());
    }
    let client_view = ClientView::new(command.clients(), client_key);
    if context.last_pane_key == Some(modal_pane)
        && client_view.read(|client| {
            client
                .tty()
                .is_dragging()
        })
        && (event_type == KeyType::MouseDrag || event_type == KeyType::MouseUp)
    {
        hit.modal_drag = true;
        hit.pane = Some(modal_pane);
        hit.loc = MouseLocation::Pane;
        let (pane_id, window_id) = mux.with_registry(|registry| mouse_pane_ids(registry, modal_pane));
        mouse.pane_id = Some(pane_id);
        mouse.window_id = Some(window_id);
        return ControlFlow::Continue(());
    }
    server_client_update_scrollbar_hover(command, client_key, event_type, -1, -1);
    // Closing the modal pane must observe a committed, ended drag.
    client_view.update(|client| {
        client
            .tty_mut()
            .end_drag()
    });
    let close_on_click = mux.with_registry(|registry| {
        registry
            .pane(modal_pane)
            .expect("modal mouse pane disappeared")
            .flags()
            .contains(PaneFlags::CLOSEONCLICK)
    });
    if close_on_click
        && (event_type == KeyType::MouseDown
            || event_type == KeyType::SecondClick
            || event_type == KeyType::TripleClick)
    {
        ServerActions::new(command.server()).kill_pane(modal_pane);
    }
    ControlFlow::Break(())
}

/// Resolves the selected pane's body, scrollbar or visible borders before recording its public IDs.
fn mouse_pane_hit(
    command: CommandBorrow<'_>,
    window_id: WindowId,
    position: Point,
    hit: &mut MouseHit,
    mouse: &mut MouseEvent,
) {
    let (x, y) = (position.x, position.y);
    let (px, py) = (
        hit.position
            .x,
        hit.position
            .y,
    );
    let Some(pane) = hit.pane else {
        hit.loc = MouseLocation::Empty;
        mouse.window_id = Some(window_id);
        soma_platform::log_debug!("mouse {x},{y} on empty area");
        return;
    };
    if !hit.modal_drag {
        (hit.loc, hit.slider_offset) = mouse_pane_location(command, pane, px as i32, py as i32);
    }
    let (pane_id, window_id) = command
        .mux()
        .with_registry(|registry| mouse_pane_ids(registry, pane));
    if hit.loc == MouseLocation::Pane {
        soma_platform::log_debug!("mouse {x},{y} on pane {pane_id}");
    } else if hit.loc == MouseLocation::Border {
        if let Some(range) = window_pane_status_get_range(command.ui(), Some(pane), px, py) {
            hit.loc = MouseLocation::try_from((MouseLocation::Control0 as u32) + range.range_argument)
                .expect("control ranges are 0-9");
        }
        soma_platform::log_debug!("mouse on pane {pane_id} border");
    } else if hit.loc == MouseLocation::ScrollbarUp
        || hit.loc == MouseLocation::ScrollbarSlider
        || hit.loc == MouseLocation::ScrollbarDown
    {
        soma_platform::log_debug!("mouse on pane {pane_id} scrollbar");
    }
    mouse.pane_id = Some(pane_id);
    mouse.window_id = Some(window_id);
}

/// Resets mismatched click sequences and arms their deadline after the event pane has been resolved.
fn record_mouse_click(
    command: CommandBorrow<'_>,
    client_key: ClientKey,
    classification: MouseClassification,
    loc: MouseLocation,
    mouse: &MouseEvent,
) -> KeyType {
    let mut event_type = classification.event_type;
    if event_type != KeyType::MouseDown
        && event_type != KeyType::SecondClick
        && event_type != KeyType::TripleClick
    {
        return event_type;
    }
    let event_pane = mouse.pane_id;
    let (x, y) = (
        classification
            .position
            .x,
        classification
            .position
            .y,
    );
    let client_view = ClientView::new(command.clients(), client_key);
    let click_order = client_view.update(|client| {
        if event_type != KeyType::MouseDown && !client.click_matches(mouse.button, loc, event_pane) {
            event_type = KeyType::MouseDown;
            soma_platform::log_debug!("click sequence reset at {x},{y}");
            client.set_click_pending(ClientFlags::DOUBLE_CLICK);
        }
        if event_type == KeyType::TripleClick || KEYC_CLICK_TIMEOUT == 0 {
            return None;
        }
        Some(
            client
                .record_click(*mouse, loc, event_pane)
                .expect("client missing click deadline order"),
        )
    });
    if let Some(click_order) = click_order {
        soma_platform::log_debug!("click timer started");
        command
            .mux()
            .deadlines()
            .arm(
                DeadlineOwner::Client(client_key),
                DeadlineKind::ClientClick,
                click_order,
                Instant::now() + Duration::from_millis(KEYC_CLICK_TIMEOUT),
            );
    }
    event_type
}

/// Ends live drags before pane-motion focus effects, then records continuing drags at their original position.
fn mouse_drag_state(
    command: CommandBorrow<'_>,
    client_key: ClientKey,
    context: &MouseClientContext,
    mut event_type: KeyType,
    classification: MouseClassification,
    hit: &MouseHit,
    mouse: &MouseEvent,
) -> (KeyType, Key) {
    let client_view = ClientView::new(command.clients(), client_key);
    let mut key = Key::UNKNOWN;
    if event_type != KeyType::MouseDrag
        && event_type != KeyType::WheelUp
        && event_type != KeyType::WheelDown
        && event_type != KeyType::DoubleClick
        && event_type != KeyType::TripleClick
        && client_view.read(|client| {
            client
                .tty()
                .is_dragging()
        })
    {
        // The release callback sees the live drag, and may re-enter the registry.
        drag::dispatch_installed(command, client_key, mouse, DragCallback::Release);
        client_view.update(|client| {
            client
                .tty_mut()
                .end_drag()
        });
        event_type = KeyType::MouseDragEnd;
    }
    if event_type == KeyType::MouseMove && hit.loc == MouseLocation::Pane {
        key = Key::MOUSEMOVE_PANE;
        focus_follows_mouse(command, context.session_owner, context.window_key, hit.pane);
    }
    if event_type == KeyType::MouseDrag
        && update_mouse_drag(command, client_key, context, classification, hit, mouse)
    {
        key = Key::DRAGGING;
    }
    (event_type, key)
}

/// Notes drag origin before selecting its retained pane and slider grab; reports an installed update action.
fn update_mouse_drag(
    command: CommandBorrow<'_>,
    client_key: ClientKey,
    context: &MouseClientContext,
    classification: MouseClassification,
    hit: &MouseHit,
    mouse: &MouseEvent,
) -> bool {
    let mux = command.mux();
    let client_view = ClientView::new(command.clients(), client_key);
    let (started_on_status, dragging) = client_view.update(|client| {
        let tty = client.tty_mut();
        let dragging = tty
            .drag_update()
            .is_some();
        let started_on_status = tty.drag_started_on_status();
        let origin = if started_on_status {
            classification.position
        } else {
            hit.position
        };
        tty.note_drag(classification.button, origin);
        (started_on_status, dragging)
    });
    if !started_on_status
        && context
            .last_pane_key
            .is_none()
        && let Some(pane) = Windows::new(mux).pane_at(
            context.window_key,
            hit.position
                .x,
            hit.position
                .y,
        )
    {
        let pane_id = mux.with_registry(|registry| {
            registry
                .pane(pane)
                .expect("mouse pane disappeared")
                .id()
                .get()
        });
        client_view.update(|client| {
            client
                .tty_mut()
                .set_last_mouse_pane(pane_id)
        });
    }
    if hit.loc == MouseLocation::ScrollbarSlider {
        client_view.update(|client| {
            let tty = client.tty_mut();
            let grab = if mouse.status_at == Some(0) {
                (hit.slider_offset + mouse.status_lines) as i32
            } else {
                hit.slider_offset as i32
            };
            tty.grab_slider(grab);
        });
    }
    dragging
}

/// Encodes an ordinary mouse binding key without modifiers or special move/drag sentinels.
fn mouse_key(event_type: KeyType, button: u32, loc: MouseLocation) -> Key {
    let button_number: u32 = match button & mouse_button::BUTTON_MASK {
        mouse_button::LEFT => 1,
        mouse_button::MIDDLE => 2,
        mouse_button::RIGHT => 3,
        mouse_button::BUTTON_6 => 6,
        mouse_button::BUTTON_7 => 7,
        mouse_button::BUTTON_8 => 8,
        mouse_button::BUTTON_9 => 9,
        mouse_button::BUTTON_10 => 10,
        mouse_button::BUTTON_11 => 11,
        _ => 0,
    };
    Key::from(
        (event_type as u64) << 32
            | (button_number as u64) << KEYC_MOUSE_BUTTON_SHIFT
            | (loc as u64) << KEYC_MOUSE_LOCATION_SHIFT,
    )
}

/// Reads the current mouse context and logs it under the original joint model/client borrow.
fn mouse_client_context(
    command: CommandBorrow<'_>,
    client_key: ClientKey,
    event: &KeyEvent,
) -> MouseClientContext {
    command
        .clients()
        .with_registry_and_clients(|models, clients| {
            let client = clients
                .client(client_key)
                .expect("mouse client disappeared");
            let session_key = client
                .session_key()
                .expect("mouse client has no session");
            let session = models
                .session(session_key)
                .expect("mouse session disappeared");
            let window = clients
                .client_current_window(models, client_key)
                .expect("mouse window disappeared");
            let window_key = window
                .key()
                .expect("mouse window has no key");
            let mouse = &event.m;
            soma_platform::log_debug!(
                "{} mouse {:02x} at {},{} (last {},{}) ({})",
                LogBytes::new(client.name()),
                mouse.button,
                mouse.x,
                mouse.y,
                mouse.last_x,
                mouse.last_y,
                client
                    .tty()
                    .drag_button(),
            );
            let last_pane_id = client
                .tty()
                .last_mouse_pane();
            let last_pane_key = last_pane_id.and_then(|id| models.pane_key_by_id(PaneId::new(id)));
            if let Some(id) = last_pane_id
                && last_pane_key.is_some()
            {
                soma_platform::log_debug!("{} mouse last pane %{}", LogBytes::new(client.name()), id);
            }
            MouseClientContext {
                session_key,
                session_id: session.id(),
                session_owner: session.option_owner(),
                window_key,
                window_id: window.id(),
                last_pane_key,
            }
        })
}

/// Snapshots protocol IDs for a registered pane and its retained window.
/// Mouse routing may outlive active window membership, so window storage rather
/// than the active-window index is used; both objects must still exist.
fn mouse_pane_ids(registry: &ModelRegistry, key: PaneKey) -> (PaneId, WindowId) {
    let pane = registry
        .pane(key)
        .expect("mouse pane disappeared");
    let window = registry
        .window_storage(
            pane.window_key()
                .expect("mouse pane has no window"),
        )
        .expect("mouse pane window disappeared");
    (pane.id(), window.id())
}

/// Port of `server_client_update_scrollbar_hover()`: only mouse moves update
/// visible overlay-scrollbar hover state in the client's current window.
/// Signed coordinates permit -1 to clear hover; hovered panes show immediately,
/// others start their hide timer, outside the geometry snapshot borrow.
fn server_client_update_scrollbar_hover(
    command: CommandBorrow<'_>,
    client: ClientKey,
    event_type: KeyType,
    mouse_x: i32,
    mouse_y: i32,
) {
    if event_type != KeyType::MouseMove {
        return;
    }
    let mux = command.mux();
    let pane_view = Panes::new(mux);
    let panes = command
        .clients()
        .with_registry_and_clients(|models, clients| {
            let window = clients.client_current_window(models, client)?;
            models.window_pane_keys(
                window
                    .key()
                    .expect("mouse window missing key"),
            )
        });
    let Some(panes) = panes else { return };
    for pane_key in panes {
        let hovered = mux.with_registry(|registry| {
            let pane = registry.pane(pane_key)?;
            let window = registry.window_storage(pane.window_key()?)?;
            if !pane.is_visible(window) {
                return None;
            }
            let size = pane.size();
            let position = pane.position();
            let width = pane
                .scrollbar_style()
                .scrollbar_width() as u32;
            let pad = pane
                .scrollbar_style()
                .scrollbar_pad() as u32;
            let mut total = width + pad;
            if total == 0 || total > size.width {
                total = size.width;
            }
            let (start, end) = if window
                .scrollbar()
                .1
                == ScrollbarPosition::Left
            {
                (position.x, position.x + total as i32 - 1)
            } else {
                let end = position.x + size.width as i32 - 1;
                (end - total as i32 + 1, end)
            };
            Some(
                pane.scrollbar_overlay(
                    window,
                    pane.scrollbar_modes(registry, window),
                    mux.screens()
                        .is_alternate(pane_key),
                ) && mouse_y >= position.y
                    && mouse_y < position.y + size.height as i32
                    && mouse_x >= start
                    && mouse_x <= end,
            )
        });
        let Some(hovered) = hovered else { continue };
        pane_view.set_scrollbar_hover(pane_key, hovered);
        if hovered {
            let mut fx = soma_mux_mux_effects::MuxEffects::new();
            pane_view.show_scrollbar(pane_key, true, &mut fx);
            mux_effects::flush(command.server(), &mut fx);
        } else {
            pane_view.start_scrollbar_timer(pane_key);
        }
    }
}

/// Resolves visible scrollbar columns for hit testing, clamping overlays to the pane interior.
/// The caller supplies the base-screen fact under its original model borrow; no effects run here.
fn mouse_scrollbar_geometry(
    pane: &Pane,
    window: &Window,
    modes: PaneScrollbarModes,
    auto_visible: bool,
    alternate: bool,
) -> (bool, (i32, i32)) {
    let overlay = pane.scrollbar_overlay(window, modes, alternate);
    if !pane.scrollbar_visible(window, modes, auto_visible, alternate) {
        return (overlay, (0, 0));
    }
    let style = pane.scrollbar_style();
    let width = style.scrollbar_width();
    let width = if overlay {
        width.min(
            pane.size()
                .width as i32,
        )
    } else {
        width
    };
    (overlay, (width, style.scrollbar_pad()))
}

/// Reads mouse policy before geometry, then checks other pane borders only if
/// the selected pane did not match. Each border's option read stays outside its
/// model borrow; early hits must not query later panes.
fn mouse_pane_location(
    command: CommandBorrow<'_>,
    pane: PaneKey,
    mouse_x: i32,
    mouse_y: i32,
) -> (MouseLocation, u32) {
    let mux = command.mux();
    let ui = command.ui();
    // Step 1: option queries borrow the registry themselves, before the geometry snapshot.
    let mode = command
        .formats()
        .pane_mode_facts(pane)
        .expect("mouse pane disappeared");
    let panes = Panes::new(mux);
    let pane_status = panes.pane_status(pane, mode);
    let pane_lines = panes.pane_border_lines(pane);
    let (slider_y, slider_height) = ui
        .with_pane_ui(pane, |ui| ui.scrollbar_slider())
        .unwrap_or((0, 0));
    // Step 2: sample geometry only after the option and slider reads above, then try the selected pane.
    let (window_key, facts, active_hides) =
        mouse_pane_geometry(command, pane, pane_status, pane_lines, (slider_y, slider_height));
    let hit = server_client_check_mouse_in_pane(&facts, mouse_x, mouse_y);
    if hit.0 != MouseLocation::Nowhere {
        return hit;
    }

    // Step 3: inspect other visible borders only after the selected pane misses.
    mouse_other_pane_border(command, window_key, &facts, active_hides, mouse_x, mouse_y)
}

/// Searches visible pane borders in window order without querying later panes after an early hit.
fn mouse_other_pane_border(
    command: CommandBorrow<'_>,
    window_key: WindowKey,
    facts: &MousePaneFacts,
    active_hides: bool,
    mouse_x: i32,
    mouse_y: i32,
) -> (MouseLocation, u32) {
    let mux = command.mux();
    let panes = Panes::new(mux);
    let borders: smallvec::SmallVec<[_; 8]> = mux.with_registry(|registry| {
        let window = registry
            .window_storage(window_key)
            .expect("mouse window disappeared");
        window
            .pane_keys()
            .collect()
    });
    for key in borders {
        let border = mouse_border_geometry(command, window_key, key, active_hides);
        let Some((
            Rect {
                origin: Point {
                    x,
                    y,
                },
                size: Size {
                    width,
                    height,
                },
            },
            floating,
            scrollbar,
        )) = border
        else {
            continue;
        };
        if floating && panes.pane_border_lines(key) == PaneBorderLines::PANE_LINES_NONE {
            continue;
        }
        let (scrollbar_width, scrollbar_pad) = scrollbar;
        let border_top = y - 1;
        let border_bottom = y + height as i32;
        let mut border_left = x - 1;
        let border_right = if facts.scrollbar_position == ScrollbarPosition::Left {
            border_left -= scrollbar_pad + scrollbar_width;
            x + width as i32
        } else {
            x + width as i32 + scrollbar_pad + scrollbar_width
        };
        if mouse_y >= y - 1 && mouse_y <= border_bottom {
            if mouse_x == border_right {
                return (MouseLocation::Border, 0);
            }
            if facts.pane_floating && mouse_x == border_left {
                return (MouseLocation::Border, 0);
            }
        }
        if mouse_x >= border_left
            && mouse_x <= x + width as i32
            && (mouse_y == border_bottom || mouse_y == border_top)
        {
            return (MouseLocation::Border, 0);
        }
    }
    (MouseLocation::Nowhere, 0)
}

/// Samples one visible border's geometry before its caller reads floating-border options outside the borrow.
fn mouse_border_geometry(
    command: CommandBorrow<'_>,
    window_key: WindowKey,
    key: PaneKey,
    active_hides: bool,
) -> Option<(Rect<i32>, bool, (i32, i32))> {
    let mux = command.mux();
    mux.with_registry(|registry| {
        let border_pane = registry.pane(key)?;
        let window = registry
            .window_storage(window_key)
            .expect("mouse window disappeared");
        if !border_pane.is_visible(window) {
            return None;
        }
        let scrollbar = if border_pane.reserves_scrollbar(
            window,
            active_hides,
            mux.screens()
                .is_alternate(key),
        ) {
            (
                border_pane
                    .scrollbar_style()
                    .scrollbar_width(),
                border_pane
                    .scrollbar_style()
                    .scrollbar_pad(),
            )
        } else {
            (0, 0)
        };
        Some((
            Rect {
                origin: border_pane.position(),
                size: border_pane.size(),
            },
            border_pane.is_floating(window.layout()),
            scrollbar,
        ))
    })
}

/// Samples pane geometry under one model borrow without moving the caller's earlier option reads.
fn mouse_pane_geometry(
    command: CommandBorrow<'_>,
    pane: PaneKey,
    pane_status: PaneStatus,
    pane_lines: PaneBorderLines,
    (slider_y, slider_height): (u32, u32),
) -> (WindowKey, MousePaneFacts, bool) {
    let mux = command.mux();
    mux.with_registry(|registry| {
        let pane = registry
            .pane(pane)
            .expect("mouse pane disappeared");
        let window_key = pane
            .window_key()
            .expect("mouse pane has no window");
        let window = registry
            .window_storage(window_key)
            .expect("mouse window disappeared");
        let modes = pane.scrollbar_modes(registry, window);
        let auto_visible = pane
            .scrollbar_facts()
            .visible;
        let alternate = mux
            .screens()
            .is_alternate(pane.model_key());
        let (scrollbar_overlay, scrollbar) =
            mouse_scrollbar_geometry(pane, window, modes, auto_visible, alternate);
        let area = Rect {
            origin: pane.position(),
            size: pane.size(),
        };
        let slider_top = area
            .origin
            .y
            + slider_y as i32;
        (
            window_key,
            MousePaneFacts {
                pane_status,
                pane_lines,
                area,
                slider_top,
                slider_bottom: slider_top + slider_height as i32 - 1,
                pane_floating: pane.is_floating(window.layout()),
                scrollbar_position: window
                    .scrollbar()
                    .1,
                scrollbar_overlay,
                scrollbar,
            },
            modes.active_hides,
        )
    })
}

/// Policy and geometry sampled at the caller's original short borrow points.
struct MousePaneFacts {
    pane_status: PaneStatus,
    pane_lines: PaneBorderLines,
    area: Rect<i32>,
    slider_top: i32,
    slider_bottom: i32,
    pane_floating: bool,
    scrollbar_position: ScrollbarPosition,
    scrollbar_overlay: bool,
    scrollbar: (i32, i32),
}

/// Pure pane/scrollbar hit test from `server_client_check_mouse_in_pane()`.
/// Returns the region and slider-relative row; Nowhere requests the caller's
/// visible-border search without moving its option reads ahead of early hits.
fn server_client_check_mouse_in_pane(
    facts: &MousePaneFacts,
    mouse_x: i32,
    mouse_y: i32,
) -> (MouseLocation, u32) {
    // Step 1: derive status and reserved-border bounds before testing either scrollbar kind.
    let &MousePaneFacts {
        pane_status,
        area,
        scrollbar_position: sb_pos,
        scrollbar_overlay,
        scrollbar,
        ..
    } = facts;
    let Point {
        x: xoff,
        y: yoff,
    } = area.origin;
    let Size {
        height,
        ..
    } = area.size;
    let (scrollbar_width, scrollbar_pad) = scrollbar;
    let pane_status_line = if pane_status == PaneStatus::Top {
        yoff - 1
    } else if pane_status == PaneStatus::Bottom {
        yoff + height as i32
    } else {
        -1
    };
    let mut border_left = xoff - 1;
    if !scrollbar_overlay && sb_pos == ScrollbarPosition::Left {
        border_left -= scrollbar_pad + scrollbar_width;
    }
    // Step 2: an overlay hit takes precedence over the pane body beneath it.
    if let Some(hit) = mouse_overlay_location(facts, mouse_x, mouse_y) {
        return hit;
    }
    // Step 3: resolve reserved scrollbars and floating borders, leaving misses for the caller's border search.
    mouse_pane_body_location(facts, mouse_x, mouse_y, pane_status_line, border_left)
}

/// Resolves overlay columns inside the pane, returning the underlying body for the remaining interior cells.
fn mouse_overlay_location(facts: &MousePaneFacts, mouse_x: i32, mouse_y: i32) -> Option<(MouseLocation, u32)> {
    let Rect {
        origin: Point {
            x: xoff,
            y: yoff,
        },
        size: Size {
            width,
            height,
        },
    } = facts.area;
    let (scrollbar_width, _) = facts.scrollbar;
    if !(facts.scrollbar_overlay
        && scrollbar_width != 0
        && mouse_y >= yoff
        && mouse_y < yoff + height as i32
        && mouse_x >= xoff
        && mouse_x < xoff + width as i32)
    {
        return None;
    }
    let (scrollbar_start, scrollbar_end) = if facts.scrollbar_position == ScrollbarPosition::Left {
        let start = xoff;
        (start, start + scrollbar_width - 1)
    } else {
        let end = xoff + width as i32 - 1;
        (end - scrollbar_width + 1, end)
    };
    if mouse_x >= scrollbar_start && mouse_x <= scrollbar_end {
        return Some(mouse_scrollbar_row(facts, mouse_y));
    }
    Some((MouseLocation::Pane, 0))
}

/// Resolves the original pane-body admission rule before reserved scrollbars and visible floating borders.
fn mouse_pane_body_location(
    facts: &MousePaneFacts,
    mouse_x: i32,
    mouse_y: i32,
    pane_status_line: i32,
    border_left: i32,
) -> (MouseLocation, u32) {
    let &MousePaneFacts {
        pane_status,
        pane_lines,
        area,
        pane_floating,
        scrollbar_position: sb_pos,
        scrollbar,
        ..
    } = facts;
    let Point {
        x: xoff,
        y: yoff,
    } = area.origin;
    let Size {
        width,
        height,
    } = area.size;
    let (scrollbar_width, scrollbar_pad) = scrollbar;
    if (pane_status != PaneStatus::Off && mouse_y != pane_status_line && mouse_y != yoff + height as i32
        || yoff == 0 && mouse_y < height as i32
        || mouse_y >= yoff && mouse_y < yoff + height as i32)
        && (sb_pos == ScrollbarPosition::Right
            && mouse_x < xoff + width as i32 + scrollbar_pad + scrollbar_width
            || sb_pos == ScrollbarPosition::Left
                && mouse_x < xoff + width as i32 - scrollbar_pad - scrollbar_width)
    {
        if sb_pos == ScrollbarPosition::Right
            && mouse_x >= xoff + width as i32 + scrollbar_pad
            && mouse_x < xoff + width as i32 + scrollbar_pad + scrollbar_width
            || sb_pos == ScrollbarPosition::Left
                && mouse_x >= xoff - scrollbar_pad - scrollbar_width
                && mouse_x < xoff - scrollbar_pad
        {
            return mouse_scrollbar_row(facts, mouse_y);
        } else if pane_floating
            && pane_lines != PaneBorderLines::PANE_LINES_NONE
            && (mouse_x == border_left || mouse_y == yoff - 1 || mouse_y == yoff + height as i32)
        {
            return (MouseLocation::Border, 0);
        } else {
            return (MouseLocation::Pane, 0);
        }
    }
    (MouseLocation::Nowhere, 0)
}

/// Classifies a scrollbar row against the sampled slider, retaining its relative grab offset.
fn mouse_scrollbar_row(facts: &MousePaneFacts, mouse_y: i32) -> (MouseLocation, u32) {
    if mouse_y < facts.slider_top {
        (MouseLocation::ScrollbarUp, 0)
    } else if mouse_y <= facts.slider_bottom {
        (MouseLocation::ScrollbarSlider, (mouse_y - facts.slider_top) as u32)
    } else {
        (MouseLocation::ScrollbarDown, 0)
    }
}

/// Handles or queues one owned key event for a registered client.
/// Ports `server_client_handle_key0()` and `server_client_handle_key_after()`.
/// Missing/unattached clients and immediately handled UI/theme keys return
/// `None`; other events append to the client queue or insert after `after`.
/// Prompt callbacks run without registry borrows and may change selection.
pub fn server_client_handle_key(
    command: CommandBorrow<'_>,
    client_key: ClientKey,
    mut event: KeyEvent,
    after: Option<QueueItemId>,
) -> Option<QueueItemId> {
    let ui = command.ui();
    // Step 1: check attachment and snapshot UI admission before handling immediate theme reports.
    let (flags, has_message, ignore_message_keys, has_prompt) = key_input_state(command, client_key)?;
    let server = command.server();
    if event.key == Key::REPORT_LIGHT_THEME {
        client_appearance::report_theme(server, client_key, ClientTheme::THEME_LIGHT);
        return None;
    }
    if event.key == Key::REPORT_DARK_THEME {
        client_appearance::report_theme(server, client_key, ClientTheme::THEME_DARK);
        return None;
    }
    if !flags.intersects(ClientFlags::READ_ONLY) {
        // Step 2: ignoring messages consume the key; other messages clear before pane or prompt callbacks.
        if has_message {
            if ignore_message_keys {
                return None;
            }
            StatusView::new(ui).clear_message(client_key);
        }
        // Step 3: dead-pane, modal-cancel and capture rules precede menu and prompt input.
        if handle_immediate_pane_key(command, client_key, &mut event) {
            return None;
        }
        // Step 4: an open menu consumes the key before either prompt layer.
        if server_client_handle_menu_key(command, client_key, &mut event) {
            return None;
        }
        // Step 5: status callbacks may retarget the pane prompt before queue admission.
        if handle_prompt_key(command, client_key, has_prompt, &event) {
            return None;
        }
    }
    // Step 6: inserted events retain their invoking client even when the anchor owns another client's queue.
    if after.is_some() {
        event.client = Some(client_key);
    }
    Some(CommandQueues::new(command).queue_key(client_key, after, event))
}

/// Snapshots the selected pane's immediate rules before dead-pane destruction, modal cancellation or capture.
fn handle_immediate_pane_key(command: CommandBorrow<'_>, client_key: ClientKey, event: &mut KeyEvent) -> bool {
    let clients = command.clients();
    let ui = command.ui();
    let mux = command.mux();
    let active_pane = clients.with_registry_and_clients(|models, clients| {
        let window = clients.client_current_window(models, client_key)?;
        let pane_key = window.active_key()?;
        let pane = models.pane(pane_key)?;
        let window = models.window_storage(pane.window_key()?)?;
        Some((
            pane_key,
            pane.flags(),
            ui.with_pane_ui(pane_key, |ui| {
                ui.current_mode_id()
                    .is_some()
            })
            .unwrap_or(false),
            window.modal_key() == Some(pane_key),
        ))
    });
    let Some((pane_key, pane_flags, has_mode, is_modal)) = active_pane else {
        return false;
    };
    if server_client_handle_dead_key(mux.mux(), clients.options(), command, pane_key, event.key) {
        return true;
    }
    if is_modal
        && pane_flags.contains(PaneFlags::CLOSEONCANCEL)
        && (event.key == Key::from_char('\u{1b}') || event.key == Key::from_char('c') | KeyModifiers::CTRL)
    {
        ServerActions::new(command.server()).kill_pane(pane_key);
        return true;
    }
    if pane_flags.contains(PaneFlags::CAPTUREALLKEYS)
        && !has_mode
        && !event
            .key
            .is_mouse()
        && !pane_flags.contains(PaneFlags::EXITED)
    {
        let _ = pane_input::send_key(
            command,
            pane_key,
            PaneKeyInput::new(Some(client_key), event.key, Some(&mut event.m)),
        );
        return true;
    }
    false
}

/// Delivers status input before finding the possibly retargeted pane prompt, with no borrow held across callbacks.
fn handle_prompt_key(
    command: CommandBorrow<'_>,
    client_key: ClientKey,
    has_prompt: bool,
    event: &KeyEvent,
) -> bool {
    if has_prompt {
        match status_key(command, client_key, event.key, Some(&event.m)) {
            PromptKeyResult::PROMPT_KEY_HANDLED | PromptKeyResult::PROMPT_KEY_CLOSE => return true,
            _ => {}
        }
    }

    // Prompt callbacks can switch windows. Search the new selection without retaining a borrow for input.
    if let Some(pane_key) = find_prompt_pane(command, client_key) {
        let outcome = deliver_pane_key(command, pane_key, Some(client_key), event.key, Some(&event.m));
        if outcome.close {
            pane_prompt::clear_prompt(command.server(), pane_key);
        }
        match outcome.result {
            PromptKeyResult::PROMPT_KEY_HANDLED
            | PromptKeyResult::PROMPT_KEY_CLOSE
            | PromptKeyResult::PROMPT_KEY_MOVE => return true,
            PromptKeyResult::PROMPT_KEY_NOT_HANDLED
                if event
                    .key
                    .is_mouse() =>
            {
                return true;
            }
            _ => {}
        }
    }
    false
}

/// Reads attachment and UI admission under the original model/client/view borrow order.
fn key_input_state(
    command: CommandBorrow<'_>,
    client_key: ClientKey,
) -> Option<(ClientFlags, bool, bool, bool)> {
    command
        .clients()
        .with_registry_and_clients(|models, clients| {
            let client = clients.client(client_key)?;
            models.session(client.session_key()?)?;
            if client
                .flags()
                .intersects(ClientFlags::UNATTACHED)
            {
                return None;
            }
            command
                .ui()
                .with_client_view(client_key, |view| {
                    (
                        client.flags(),
                        view.message_string()
                            .is_some(),
                        view.message_ignore_keys(),
                        view.prompt()
                            .is_some(),
                    )
                })
        })
}

/// Finds the selected window's prompt after status callbacks, preferring its active pane.
/// Visibility and prompt reads retain their order without holding a model borrow across UI access.
fn find_prompt_pane(command: CommandBorrow<'_>, client_key: ClientKey) -> Option<PaneKey> {
    let ui = command.ui();
    let prompt_window = command
        .clients()
        .with_registry_and_clients(|models, clients| {
            let window = clients.client_current_window(models, client_key)?;
            let active = window
                .active_key()
                .map(|pane_key| {
                    let pane = models
                        .pane(pane_key)
                        .expect("active pane is registered");
                    (pane_key, pane.is_visible(window))
                });
            Some((
                window.key()?,
                active,
                window
                    .pane_keys()
                    .count(),
            ))
        });
    prompt_window.and_then(|(window, active, count)| {
        if let Some((key, visible)) = active
            && ui
                .with_pane_ui(key, |ui| ui.has_prompt())
                .unwrap_or(false)
        {
            return visible.then_some(key);
        }
        for index in 0..count {
            let (key, visible) = command
                .mux()
                .with_registry(|models| {
                    let window = models
                        .window_storage(window)
                        .expect("prompt window is registered");
                    let key = window
                        .pane_keys()
                        .nth(index)
                        .expect("window pane is registered");
                    let pane = models
                        .pane(key)
                        .expect("window pane is registered");
                    (key, pane.is_visible(window))
                });
            if ui
                .with_pane_ui(key, |ui| ui.has_prompt())
                .unwrap_or(false)
                && visible
            {
                return Some(key);
            }
        }
        None
    })
}

/// Retains the selected dispatch table and, for a mode override, the original client-table snapshot.
/// Both owners stay alive through retries and callbacks, even when the client switches tables.
fn select_dispatch_tables(
    command: CommandBorrow<'_>,
    client: &ClientView<'_>,
    default_table: &[u8],
    mode: Option<ModeId>,
) -> (KeyTableRef, Option<KeyTableRef>) {
    let client_table = client
        .read(Client::key_table_ref)
        .expect("active client has a key table");
    if client_table
        .table()
        .name()
        != default_table
    {
        return (client_table, None);
    }
    let mode_table = mode.and_then(|mode| {
        Modes::new(command.ui())
            .with_mode(mode, |mode| mode.key_table())
            .flatten()
    });
    let Some(name) = mode_table else {
        return (client_table, None);
    };
    let table = KeyTableRef::lookup(
        command
            .clients()
            .bindings(),
        name.as_bytes(),
        true,
    )
    .expect("created mode key table should exist");
    (table, Some(client_table))
}

/// Selects the event's client, else the queue item's invoking client, while it is still registered.
/// The session is reported only while it is live; stale clients yield `None`.
fn key_callback_client(
    command: CommandBorrow<'_>,
    item: QueueItemId,
    event: &KeyEvent,
) -> Option<(ClientKey, Option<SessionKey>, ClientFlags)> {
    let client_key = match event.client {
        Some(client) => client,
        None => CommandQueues::new(command)
            .item(item)
            .client_key()?,
    };
    command
        .clients()
        .with_registry_and_clients(|models, clients| {
            let client = clients.client(client_key)?;
            let session = client
                .session_key()
                .filter(|session| {
                    models
                        .session(*session)
                        .is_some()
                });
            Some((client_key, session, client.flags()))
        })
}

/// Port of `server_client_key_callback()`: records client/session activity
/// before mouse and read-only checks, resolves target and paste routing, then
/// dispatches prefix/repeat bindings or forwards bytes/keys to the pane.
/// Queue/event identity selects the client; stale clients are a normal no-op.
/// Reentrant binding/drag effects use snapshots, and latest-client updates
/// happen last except for focus-out. Handled keys return normal command flow.
pub(crate) fn server_client_key_callback(
    command: CommandBorrow<'_>,
    item: QueueItemId,
    mut event: KeyEvent,
) -> error::Result<QueueFlow> {
    // Step 1: resolve the invoking client before activity and mouse classification effects.
    let Some((client_key, session, flags)) = key_callback_client(command, item, &event) else {
        return Ok(QueueFlow::Normal);
    };
    let mut key = event.key;
    // Step 2: dispatch attached input and preserve its final key for latest-client tracking.
    if let Some(session) = session.filter(|_| !flags.intersects(ClientFlags::UNATTACHED)) {
        key = dispatch_attached_key(command, item, client_key, session, flags, &mut event);
    }
    // Step 3: latest-client tracking observes the final key, including the paste sentinel.
    if session.is_some() && key != Key::FOCUS_OUT {
        client_session::update_latest_client(command.server(), client_key);
    }
    Ok(QueueFlow::Normal)
}

/// Records activity before mouse admission, then dispatches bindings, paste bytes or a pane key.
fn dispatch_attached_key(
    command: CommandBorrow<'_>,
    item: QueueItemId,
    client_key: ClientKey,
    session: SessionKey,
    flags: ClientFlags,
    event: &mut KeyEvent,
) -> Key {
    let clients = command.clients();
    let mux = command.mux();
    let options = clients.options();
    let client = ClientView::new(clients, client_key);
    let activity = Timestamp::now();
    client.update(|client| client.record_key_activity(activity));
    Sessions::new(mux).update_activity(session, Some(activity));
    let key = match dispatch_mouse_key(command, client_key, flags, event) {
        ControlFlow::Break(key) => return key,
        ControlFlow::Continue(key) => key,
    };

    // Snapshot target values before paste or binding effects can re-enter the registry.
    let target = key_dispatch_target(command, client_key, key, &event.m);
    let pane = key_dispatch_pane(command, &target);
    let pane_key = pane.map(|(key, ..)| key);
    match key_route(command, &client, session, key, pane) {
        KeyRoute::Bindings => {
            if let KeyTableOutcome::Consumed =
                dispatch_key_tables(command, item, client_key, session, event, &target, pane)
            {
                return key;
            }
        }
        KeyRoute::Paste => {
            if client.read(|client| {
                client
                    .flags()
                    .intersects(ClientFlags::READ_ONLY)
            }) {
                return key;
            }
            if !event
                .bytes
                .is_empty()
            {
                let paste_pane = pane_key.expect("paste target pane is live");
                pane_input::paste(command, paste_pane, key, &event.bytes);
            }
            return Key::NONE;
        }
        KeyRoute::Pane => {}
    }

    let handled_dead_key =
        pane_key.is_some_and(|pane| server_client_handle_dead_key(mux.mux(), options, command, pane, key));
    if !handled_dead_key
        && !client.read(|client| {
            client
                .flags()
                .intersects(ClientFlags::READ_ONLY)
        })
        && let Some(pane) = pane_key
    {
        let _ =
            pane_input::send_key(command, pane, PaneKeyInput::new(Some(client_key), key, Some(&mut event.m)));
    }
    key
}

/// Classifies mouse input, stopping before event-key replacement when a drag handles the report.
fn dispatch_mouse_key(
    command: CommandBorrow<'_>,
    client_key: ClientKey,
    flags: ClientFlags,
    event: &mut KeyEvent,
) -> ControlFlow<Key, Key> {
    event
        .m
        .valid = false;
    let key = event.key;
    if key != Key::MOUSE && key != Key::DOUBLECLICK {
        return ControlFlow::Continue(key);
    }
    if flags.intersects(ClientFlags::READ_ONLY) {
        return ControlFlow::Break(key);
    }
    let key = server_client_check_mouse(command, client_key, event);
    if key == Key::UNKNOWN {
        return ControlFlow::Break(key);
    }
    event
        .m
        .valid = true;
    event
        .m
        .key = key;
    if key.base() == Key::DRAGGING {
        ClientOutput::send(
            command
                .clients()
                .output(),
            client_key,
            TtyOutputCommand::SyncStart,
        );
        drag::dispatch_installed(command, client_key, &event.m, DragCallback::Update);
        return ControlFlow::Break(key);
    }
    event.key = key;
    ControlFlow::Continue(key)
}

/// The mutually exclusive routes after mouse admission and target selection.
enum KeyRoute {
    Bindings,
    Pane,
    Paste,
}

/// Preserves short-circuit paste detection before capture-all and focus bypasses.
fn key_route(
    command: CommandBorrow<'_>,
    client: &ClientView<'_>,
    session: SessionKey,
    key: Key,
    pane: Option<(PaneKey, PaneId, PaneFlags, Option<ModeId>)>,
) -> KeyRoute {
    let clients = command.clients();
    // The view resolves the session's inheritance chain at each read, not here.
    let session_options = clients
        .options()
        .at(OptionOwner::Session(session));
    let paste_ms = session_options.number(b"assume-paste-time");
    let disabled_mouse = key.is_mouse() && session_options.number(b"mouse") == 0;
    if disabled_mouse {
        return KeyRoute::Paste;
    }
    let bracket_paste = client.update(|client| client.is_bracket_paste(clients, key));
    if bracket_paste {
        return KeyRoute::Paste;
    }
    let can_assume_paste =
        !key.is_mouse() && key != Key::FOCUS_IN && key != Key::FOCUS_OUT && !key.has(KeyModifiers::SENT);
    let assumed_paste = can_assume_paste && client.update(|client| client.is_assume_paste(clients, paste_ms));
    if assumed_paste {
        return KeyRoute::Paste;
    }
    let capture_all = pane.is_some_and(|(_, _, flags, mode_id)| {
        flags.contains(PaneFlags::CAPTUREALLKEYS) && !flags.contains(PaneFlags::EXITED) && mode_id.is_none()
    }) && !key.is_mouse();
    let focus_event = key == Key::FOCUS_IN || key == Key::FOCUS_OUT;
    if capture_all || focus_event {
        KeyRoute::Pane
    } else {
        KeyRoute::Bindings
    }
}

/// Whether table dispatch consumed the key or left pane forwarding to its caller.
enum KeyTableOutcome {
    Consumed,
    Forward,
}

/// A default-table retry reloads leases; final consumption only switches the client and redraws.
#[derive(Clone, Copy)]
enum DefaultTableAction {
    Retry {
        reset_first: bool,
    },
    Consume,
}

/// A lookup either finishes or returns a table change while keeping its cloned binding alive.
enum KeyTableStep {
    Done(KeyTableOutcome),
    Reset {
        clear_repeating: bool,
        action: DefaultTableAction,
        binding: Option<KeyBinding>,
    },
}

/// The dispatch leases retain the selected table, the first-table marker and any mode override's client table.
struct DispatchTables {
    table: KeyTableRef,
    first: KeyTableRef,
    client_table: Option<KeyTableRef>,
}

impl DispatchTables {
    /// Resets the client before releasing/reloading leases, preserving each retry's first-table policy.
    fn reset_default(
        mut self,
        client: &ClientView<'_>,
        default_table: &[u8],
        clear_repeating: bool,
        action: DefaultTableAction,
    ) -> Self {
        client.set_key_table(Some(default_table));
        client.update(|client| {
            if clear_repeating {
                client.set_repeating(false);
            }
            client.request_status_redraw();
        });
        let DefaultTableAction::Retry {
            reset_first,
        } = action
        else {
            return self;
        };
        self.table
            .release();
        self.table = client
            .read(Client::key_table_ref)
            .expect("active client has a key table");
        if reset_first {
            self.first
                .release();
            self.first = self
                .table
                .retain();
        }
        self
    }

    /// Releases dispatch owners at the single exit, in selected/first/client-table order.
    fn release(self) {
        self.table
            .release();
        self.first
            .release();
        if let Some(client_table) = self.client_table {
            client_table.release();
        }
    }
}

/// Policy and pane identity sampled before table retries or reentrant binding effects.
struct KeyTableDispatch {
    default_table: BString,
    repeat_time: u32,
    initial_repeat_time: u32,
    prefix: Key,
    prefix2: Key,
    prefix_delay: u64,
    pane_id: Option<PaneId>,
}

/// Owns table leases across prefix selection, lookup retries and binding callbacks, with one release point.
fn dispatch_key_tables(
    command: CommandBorrow<'_>,
    item: QueueItemId,
    client_key: ClientKey,
    session: SessionKey,
    event: &KeyEvent,
    target: &ResolvedTarget,
    pane: Option<(PaneKey, PaneId, PaneFlags, Option<ModeId>)>,
) -> KeyTableOutcome {
    let client = ClientView::new(command.clients(), client_key);
    let options = command
        .clients()
        .options();
    let session_options = options.at(OptionOwner::Session(session));
    // Options are stable until binding dispatch and must be read outside client borrows.
    let dispatch = KeyTableDispatch {
        default_table: client.default_key_table(),
        repeat_time: session_options.number(b"repeat-time") as u32,
        initial_repeat_time: session_options.number(b"initial-repeat-time") as u32,
        prefix: Key::from(session_options.number(b"prefix") as u64),
        prefix2: Key::from(session_options.number(b"prefix2") as u64),
        prefix_delay: options
            .at(OptionOwner::Global)
            .number(b"prefix-timeout") as u64,
        pane_id: pane.map(|(_, id, ..)| id),
    };
    let mode = pane.and_then(|(_, _, _, mode)| mode);
    let (table, client_table) = select_dispatch_tables(command, &client, &dispatch.default_table, mode);
    let first = table.retain();
    let mut tables = DispatchTables {
        table,
        first,
        client_table,
    };
    let outcome = loop {
        if dispatch_prefix_key(&client, &tables.table, event.key, &dispatch) {
            break KeyTableOutcome::Consumed;
        }
        match lookup_dispatch_table(command, item, client_key, event, target, &tables, &dispatch) {
            KeyTableStep::Done(outcome) => break outcome,
            KeyTableStep::Reset {
                clear_repeating,
                action,
                binding,
            } => {
                tables = tables.reset_default(&client, &dispatch.default_table, clear_repeating, action);
                // The old lookup's cloned binding outlives lease replacement, as in the original retry.
                drop(binding);
                if matches!(action, DefaultTableAction::Consume) {
                    break KeyTableOutcome::Consumed;
                }
            }
        }
    };
    tables.release();
    outcome
}

/// Gives either configured prefix precedence whenever a table change restarts dispatch.
fn dispatch_prefix_key(
    client: &ClientView<'_>,
    table: &KeyTableRef,
    key: Key,
    dispatch: &KeyTableDispatch,
) -> bool {
    let key0 = key.base_with_modifiers();
    let prefix_key = key0
        == dispatch
            .prefix
            .base_with_modifiers()
        || key0
            == dispatch
                .prefix2
                .base_with_modifiers();
    if !prefix_key
        || table
            .table()
            .name()
            == b"prefix"
    {
        return false;
    }
    client.set_key_table(Some(b"prefix"));
    client.update(Client::request_status_redraw);
    true
}

/// Tries the exact key then Any under one flag snapshot, returning explicit table-change decisions.
fn lookup_dispatch_table(
    command: CommandBorrow<'_>,
    item: QueueItemId,
    client_key: ClientKey,
    event: &KeyEvent,
    target: &ResolvedTarget,
    tables: &DispatchTables,
    dispatch: &KeyTableDispatch,
) -> KeyTableStep {
    let client = ClientView::new(command.clients(), client_key);
    let flags = client.read(Client::flags);
    let key_table = tables
        .table
        .table();
    let table_name = LogBytes::new(key_table.name());
    let mut key0 = event
        .key
        .base_with_modifiers();
    loop {
        if let Some(id) = dispatch.pane_id {
            soma_platform::log_debug!("key table {} (pane %{})", table_name, id.get());
        } else {
            soma_platform::log_debug!("key table {} (no pane)", table_name);
        }
        if flags.intersects(ClientFlags::REPEAT) {
            soma_platform::log_debug!("currently repeating");
        }
        let binding = key_table.binding_cloned(key0);
        if dispatch_prefix_expired(&client, &tables.table, dispatch.prefix_delay, flags, binding.as_ref()) {
            return KeyTableStep::Reset {
                clear_repeating: false,
                action: DefaultTableAction::Retry {
                    reset_first: true,
                },
                binding,
            };
        }
        let nonrepeating_match = flags.intersects(ClientFlags::REPEAT)
            && binding
                .as_ref()
                .is_some_and(|binding| !binding.repeat());
        if nonrepeating_match {
            soma_platform::log_debug!("found in key table {} (not repeating)", table_name);
            return KeyTableStep::Reset {
                clear_repeating: true,
                action: DefaultTableAction::Retry {
                    reset_first: true,
                },
                binding,
            };
        }
        if let Some(found) = binding.as_ref() {
            soma_platform::log_debug!("found in key table {}", table_name);
            dispatch_found_binding(command, item, client_key, event, target, found, dispatch);
            return KeyTableStep::Done(KeyTableOutcome::Consumed);
        }
        if key0 != Key::ANY {
            key0 = Key::ANY;
            continue;
        }
        return dispatch_missing_binding(tables, &dispatch.default_table, event.key, flags);
    }
}

/// Checks timeout after each lookup, allowing only a repeating match to keep an expired prefix table.
fn dispatch_prefix_expired(
    client: &ClientView<'_>,
    table: &KeyTableRef,
    prefix_delay: u64,
    flags: ClientFlags,
    binding: Option<&KeyBinding>,
) -> bool {
    if prefix_delay == 0
        || table
            .table()
            .name()
            != b"prefix"
        || client.read(Client::key_table_activity_diff) <= prefix_delay
    {
        return false;
    }
    if flags.intersects(ClientFlags::REPEAT) && binding.is_some_and(KeyBinding::repeat) {
        soma_platform::log_debug!("prefix timeout ignored, repeat is active");
        return false;
    }
    soma_platform::log_debug!("prefix timeout exceeded");
    true
}

/// Commits repeat bookkeeping and its deadline before redraw and queued binding dispatch.
fn dispatch_found_binding(
    command: CommandBorrow<'_>,
    item: QueueItemId,
    client_key: ClientKey,
    event: &KeyEvent,
    target: &ResolvedTarget,
    binding: &KeyBinding,
    dispatch: &KeyTableDispatch,
) {
    let client = ClientView::new(command.clients(), client_key);
    let (repeat, repeat_order) = client.update(|client| {
        let repeat = client.repeat_time(binding, dispatch.repeat_time, dispatch.initial_repeat_time);
        if repeat != 0 {
            client.set_repeating(true);
            client.record_key_binding(binding.key());
        } else {
            client.set_repeating(false);
        }
        (repeat, client.repeat_deadline_order())
    });
    if repeat == 0 {
        client.set_key_table(Some(&dispatch.default_table));
    }
    if repeat != 0 {
        command
            .mux()
            .deadlines()
            .arm(
                DeadlineOwner::Client(client_key),
                DeadlineKind::ClientKeyRepeat,
                repeat_order.expect("client missing repeat deadline order"),
                Instant::now() + Duration::from_millis(u64::from(repeat)),
            );
    }
    client.update(Client::request_status_redraw);
    key_bindings_dispatch(command, binding, Some(item), Some(client_key), Some(event), Some(target));
}

/// After Any misses, preserves movement forwarding and the first-table rule for root retries.
fn dispatch_missing_binding(
    tables: &DispatchTables,
    default_table: &[u8],
    key: Key,
    flags: ClientFlags,
) -> KeyTableStep {
    if key == Key::MOUSEMOVE_PANE
        || key == Key::MOUSEMOVE_STATUS
        || key == Key::MOUSEMOVE_STATUS_LEFT
        || key == Key::MOUSEMOVE_STATUS_RIGHT
        || key == Key::MOUSEMOVE_STATUS_DEFAULT
        || key == Key::MOUSEMOVE_BORDER
    {
        return KeyTableStep::Done(KeyTableOutcome::Forward);
    }
    let table = tables
        .table
        .table();
    soma_platform::log_debug!("not found in key table {}", LogBytes::new(table.name()));
    let repeating = flags.intersects(ClientFlags::REPEAT);
    if table.name() != default_table || repeating {
        soma_platform::log_debug!("trying in root table");
        return KeyTableStep::Reset {
            clear_repeating: true,
            action: DefaultTableAction::Retry {
                reset_first: repeating,
            },
            binding: None,
        };
    }
    if tables
        .first
        .ptr_eq(&tables.table)
        || repeating
    {
        return KeyTableStep::Done(KeyTableOutcome::Forward);
    }
    KeyTableStep::Reset {
        clear_repeating: false,
        action: DefaultTableAction::Consume,
        binding: None,
    }
}

/// Retains only pane values before paste and key-table effects can re-enter either store.
fn key_dispatch_pane(
    command: CommandBorrow<'_>,
    target: &ResolvedTarget,
) -> Option<(PaneKey, PaneId, PaneFlags, Option<ModeId>)> {
    command
        .mux()
        .with_registry(|registry| {
            target
                .pane
                .and_then(|pane| registry.pane(pane))
                .map(|pane| {
                    (
                        pane.model_key(),
                        pane.id(),
                        pane.flags(),
                        command
                            .ui()
                            .with_pane_ui(pane.model_key(), |ui| ui.current_mode_id())
                            .flatten(),
                    )
                })
        })
}

/// Port of `server_client_handle_menu_key()`: translates mouse coordinates
/// from the client viewport/status into the current window menu, dispatches
/// an owned event copy, queues a selected command and closes the menu when requested. Returns false
/// without a current menu, otherwise true even if the key does not close it.
///
/// # Panics
/// Panics on conflicting storage borrows or inconsistent current-window/client registration.
fn server_client_handle_menu_key(
    command: CommandBorrow<'_>,
    client_key: ClientKey,
    event: &mut KeyEvent,
) -> bool {
    let ui = command.ui();
    let target = command
        .clients()
        .with_registry_and_clients(|models, clients| {
            let window = clients.client_current_window(models, client_key)?;
            let client = clients
                .client(client_key)
                .expect("menu client");
            Some((
                window
                    .key()
                    .expect("menu window key"),
                client
                    .tty()
                    .viewport()
                    .area,
            ))
        });
    let Some((window_key, view)) = target else { return false };
    let has_menu = ui
        .with_window_ui(window_key, |ui| {
            ui.menu()
                .is_some()
        })
        .unwrap_or(false);
    if !has_menu {
        return false;
    }
    let mut new_event = event.clone();
    if event
        .key
        .is_mouse()
    {
        let mouse = &mut new_event.m;
        mouse.status_at = StatusView::new(ui).at_line(client_key);
        mouse.status_lines = StatusView::new(ui).line_size(client_key);
        let (offset_x, offset_y) = (
            view.origin
                .x,
            view.origin
                .y,
        );
        // A terminal mouse report can reach u32::MAX before viewport translation.
        mouse.x = mouse
            .x
            .wrapping_add(offset_x);
        if mouse.status_at == Some(0) {
            if mouse.y < mouse.status_lines {
                mouse.y = u32::MAX;
                mouse.x = mouse.y;
            } else {
                mouse.y = (mouse.y - mouse.status_lines).wrapping_add(offset_y);
            }
        } else if mouse
            .bottom_status_row()
            .is_some_and(|row| mouse.y >= row)
        {
            mouse.y = u32::MAX;
            mouse.x = mouse.y;
        } else {
            mouse.y = mouse
                .y
                .wrapping_add(offset_y);
        }
    }
    let input = MenuKeyInput {
        key: new_event.key,
        mouse: &new_event.m,
    };
    settle_menu_key(command, client_key, window_key, menu_key(ui, window_key, input));
    true
}

/// Port of the `menu_key()` caller tail: redraw keeps the menu open; submission is queued before close.
fn settle_menu_key(
    command: CommandBorrow<'_>,
    client_key: ClientKey,
    window_key: WindowKey,
    outcome: MenuKeyOutcome,
) {
    // Step 1: settle the menu's decision before dispatching any later input handler.
    match outcome {
        MenuKeyOutcome::Keep => {}
        MenuKeyOutcome::Redraw => ServerActions::new(command.server()).redraw_window_menu(window_key),
        MenuKeyOutcome::Close => menu_close(command.server(), window_key),
        MenuKeyOutcome::Continue {
            continuation,
            key,
        } => {
            continue_menu(command, continuation, key);
            menu_close(command.server(), window_key);
        }
        MenuKeyOutcome::Submit(submission) => {
            CommandQueues::new(command).queue_menu_command(
                client_key,
                &submission.command,
                submission.target,
                submission.event,
            );
            menu_close(command.server(), window_key);
        }
    }
}

/// Delivers one taken menu selection outside UI borrows, before the caller closes the menu.
pub(crate) fn continue_menu(command: CommandBorrow<'_>, continuation: MenuContinuation, key: Key) {
    match continuation {
        MenuContinuation::TreeMenu {
            tree,
            client,
            line,
        } => {
            if key == Key::NONE {
                return;
            }
            let Some(tree) = tree.upgrade() else { return };
            super::mode::list::input::TreeInput::select_menu_key(command, &tree, client, line, key);
        }
    }
}

/// Port of `server_client_handle_dead_key()`: a non-mouse, non-paste key
/// dismisses an exited pane only for remain-on-exit modes 3/4. Clears that
/// option before destruction; returns whether the key consumed the pane.
fn server_client_handle_dead_key(
    mux: &MuxState,
    options: OptionViews<'_>,
    command: CommandBorrow<'_>,
    pane_key: PaneKey,
    key: Key,
) -> bool {
    if key.is_mouse() || key.is_paste() {
        return false;
    }
    let exited = {
        let registry = mux.borrow_registry();
        registry
            .pane(pane_key)
            .is_some_and(|pane| {
                pane.flags()
                    .contains(PaneFlags::EXITED)
            })
    };
    if !exited {
        return false;
    }
    let remain_on_exit = options
        .at(OptionOwner::Pane(pane_key))
        .number(b"remain-on-exit");
    if remain_on_exit != 3 && remain_on_exit != 4 {
        return false;
    }
    {
        let mut registry = mux
            .registry()
            .borrow_mut();
        let pane = registry
            .pane_mut(pane_key)
            .expect("registered pane disappeared");
        pane.options_mut()
            .set_number(b"remain-on-exit", 0);
    }
    ServerActions::new(command.server()).destroy_pane(pane_key, false);
    true
}

/// Port of `server_client_click_timer()`: converts the saved second click into
/// a queued DOUBLECLICK if no third arrived, then clears pending click flags.
/// Missing clients are ignored; key admission follows normal attachment rules.
pub fn server_client_click_deadline(command: CommandBorrow<'_>, clients: &ClientState, key: ClientKey) {
    soma_platform::log_debug!("click timer expired");
    let click = {
        clients.assert_registry_unborrowed();
        let clients = clients
            .registry()
            .borrow();
        clients
            .client(key)
            .and_then(|client| {
                client
                    .flags()
                    .contains(ClientFlags::TRIPLE_CLICK)
                    .then_some(client.click_event())
            })
    };
    if let Some(mouse) = click {
        let event = KeyEvent {
            key: Key::DOUBLECLICK,
            m: mouse,
            ..KeyEvent::default()
        };
        let _ = server_client_handle_key(command, key, event, None);
    }
    {
        let mut clients = clients
            .registry()
            .borrow_mut();
        if let Some(client) = clients.client_mut(key) {
            client.set_click_pending(ClientFlags::empty());
        }
    }
}

/// Resolves `server_client_key_callback()`'s affected pane before key-table or paste effects.
/// Mouse targets take precedence; failed/non-mouse lookups use the client's current target and original log order.
/// # Panics
/// The invoking client and any selected model relationships must remain live.
fn key_dispatch_target(
    command: CommandBorrow<'_>,
    client: ClientKey,
    key: Key,
    mouse: &MouseEvent,
) -> ResolvedTarget {
    let mux = command.mux();
    let clients = command.clients();
    let mouse_target = if key.is_mouse() {
        mux.with_registry(|registry| {
            registry
                .targets()
                .mouse_target(mouse)
        })
    } else {
        None
    };
    if let Some(target) = mouse_target {
        return target;
    }
    mux.with_registry_and_pane_process(|models, processes| {
        clients.with_clients(|clients| {
            ClientTargets::new(models, processes, clients).client_target(Some(client), SessionChoice::MostRecent)
        })
    })
    .unwrap_or(ResolvedTarget::EMPTY)
}

/// Queues a binding after its triggering item or on the selected client's queue.
/// Read-only admission stays in the command owner; the existing value is retained only when accepted.
pub fn key_bindings_dispatch(
    command: CommandBorrow<'_>,
    binding: &KeyBinding,
    after: Option<QueueItemId>,
    client: Option<ClientKey>,
    event: Option<&KeyEvent>,
    target: Option<&ResolvedTarget>,
) -> QueueItemId {
    let read_only = command
        .clients()
        .with_clients(|clients| {
            client
                .and_then(|client| clients.client(client))
                .is_some_and(|client| {
                    client
                        .flags()
                        .contains(ClientFlags::READ_ONLY)
                })
        });
    CommandQueues::new(command).queue_binding(
        binding.command_list(),
        after,
        client,
        event,
        target,
        BindingPolicy::new(binding.repeat(), read_only),
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use soma_runtime::runtime_startup;

    use crate::test_fixtures as command_test_support;
    use crate::test_fixtures::CommandFixture;

    /// Keeps standalone classifier tests on a real, issued client identity rather than a forged owner.
    fn detached_client(core: &CommandFixture) -> Client {
        let key = test_fixtures::register_test_client(core, b"classifier");
        core.client_borrow()
            .with_clients_mut(|clients| assert!(clients.detach_client(key)));
        ClientView::new(core.client_borrow(), key).release();
        core.client_borrow()
            .with_clients_mut(|clients| {
                clients
                    .remove_client(key)
                    .unwrap()
            })
    }

    /// Discovers a minimal terminal through the same capability boundary as client identification.
    fn install_terminal(core: &CommandFixture, client: ClientKey) {
        use soma_tty::client_terminal::ClientTerminal;
        use soma_tty::term::{TermDiscoveryInput, tty_term_create};

        let capabilities =
            [BString::from("clear=clear"), BString::from("cup=C%i%p1%d;%p2%d;"), BString::from("Sync=S%p1%d;")];
        let mut terminal = ClientTerminal::new();
        let term = tty_term_create(
            core.client_borrow()
                .tty(),
            &mut terminal,
            TermDiscoveryInput {
                client_name: b"dispatch",
                name: b"test",
                capabilities: &capabilities,
                colorterm: None,
                configured_features: Vec::new(),
                overrides: Vec::new(),
            },
        )
        .term
        .unwrap();
        ClientView::new(core.client_borrow(), client).update(|client| {
            client
                .tty_mut()
                .install_term(term)
        });
    }

    mod key_activity {

        /// Given an attached read-only client, when a mouse key drains, then activity advances before rejection.
        #[test]
        fn read_only_mouse_updates_activity_and_preserves_the_previous_time() {
            use jiff::Timestamp;
            use soma_client::client_view::ClientView;
            use soma_command::queue::queues::cmdq_next;
            use soma_kernel::client_flags::ClientFlags;
            use soma_kernel::key::key::Key;
            use soma_kernel::key_event::KeyEvent;
            use soma_runtime::runtime_startup;

            use crate::key_dispatch::server_client_handle_key;
            use crate::test_fixtures as command_test_support;
            use crate::test_fixtures::root::clients as test_fixtures;
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let owner = command_test_support::test_core();
            let core = owner.shared_state();
            let mut driver = command_test_support::IoFixture::start(owner).unwrap();
            let session = test_fixtures::session(&core, b"activity");
            let key = test_fixtures::register_test_client_with_flags_and_session(
                &core,
                b"activity",
                ClientFlags::READ_ONLY,
                Some(session),
            );
            let previous = Timestamp::new(123, 456_000).unwrap();
            ClientView::new(core.client_borrow(), key).update(|client| client.record_key_activity(previous));
            let event = KeyEvent {
                key: Key::MOUSE,
                ..KeyEvent::default()
            };
            server_client_handle_key(core.command_borrow(), key, event, None).unwrap();

            // When
            assert_eq!(cmdq_next(core.command_borrow(), Some(key), &mut driver.io_context()), 1);

            // Then
            ClientView::new(core.client_borrow(), key).read(|client| {
                assert!(
                    client
                        .activity_time()
                        .as_second()
                        > previous.as_second(),
                    "activity did not advance"
                );
                assert!(
                    (0..1_000_000).contains(
                        &client
                            .activity_time()
                            .subsec_microsecond()
                    ),
                    "activity is not in microseconds"
                );
            });
        }
    }

    mod mouse {
        use soma_kernel::mouse::MouseEvent;

        use super::*;

        mod drag_lifecycle {
            use soma_tty::client_tty::tty::DragAction;

            use super::*;

            #[test]
            fn a_press_releases_the_live_drag_before_clearing_it() {
                with_mouse_target(|core, window, _, client| {
                    let pane = dispatch_witnesses::floating_target(core, window);
                    let pane_id = core
                        .mux_borrow()
                        .with_registry(|models| {
                            models
                                .pane(pane)
                                .unwrap()
                                .id()
                        });
                    let view = ClientView::new(core.client_borrow(), client);
                    let session = view
                        .read(Client::session_key)
                        .unwrap();
                    view.update(|client| {
                        let tty = client.tty_mut();
                        tty.note_drag(
                            mouse_button::LEFT,
                            Point {
                                x: 5,
                                y: 2,
                            },
                        );
                        tty.set_last_mouse_pane(pane_id.get());
                        tty.set_drag_update(Some(DragAction::CopyUpdate));
                        tty.set_drag_release(Some(DragAction::SplitResize));
                    });
                    let mut event = mouse_event(6, 2, mouse_button::LEFT);

                    assert_eq!(
                        server_client_check_mouse(core.command_borrow(), client, &mut event),
                        Key::MOUSEDRAGEND1_PANE
                    );
                    assert_mouse_target(core, &event.m, session, Some(window), Some(pane));
                    assert_eq!(
                        core.mux_borrow()
                            .with_registry(|models| models
                                .pane(pane)
                                .unwrap()
                                .size()),
                        Size {
                            width: 1,
                            height: 1
                        },
                        "release must resize using the live drag origin before end_drag forgets it"
                    );
                    view.read(|client| {
                        let tty = client.tty();
                        assert!(!tty.is_dragging());
                        assert_eq!(
                            (tty.drag_update(), tty.drag_release(), tty.last_mouse_pane()),
                            (None, None, None)
                        );
                        assert!(!tty.is_slider_scrolling());
                        assert_eq!(tty.slider_grab(), -1);
                    });
                });
            }

            #[test]
            fn slider_drag_grabs_the_relative_row_plus_only_top_status_lines() {
                use soma_server::terminal_viewport;
                for top in [false, true] {
                    with_mouse_target(|core, window, pane, client| {
                        let x = scrollbar_target(core, window, pane, client);
                        let view = ClientView::new(core.client_borrow(), client);
                        let session = view
                            .read(Client::session_key)
                            .unwrap();
                        core.mux_borrow()
                            .with_registry_mut(|models| {
                                models
                                    .session_mut(session)
                                    .unwrap()
                                    .set_status_geometry(2, i32::from(!top));
                            });
                        terminal_viewport::update_client(core.server_borrow(), client);
                        let y = if top { 4 } else { 2 };
                        let mut event = mouse_event(x + 1, y, mouse_button::DRAG | mouse_button::LEFT);
                        event
                            .m
                            .last_x = x;
                        event
                            .m
                            .last_y = y;
                        event
                            .m
                            .last_button = mouse_button::LEFT;

                        assert_eq!(
                            server_client_check_mouse(core.command_borrow(), client, &mut event),
                            Key::MOUSEDRAG1_SCROLLBAR_SLIDER
                        );
                        assert_mouse_target(core, &event.m, session, Some(window), Some(pane));
                        assert_eq!(
                            (
                                event
                                    .m
                                    .status_at,
                                event
                                    .m
                                    .status_lines
                            ),
                            (Some(if top { 0 } else { 3 }), 2)
                        );
                        let pane_id = core
                            .mux_borrow()
                            .with_registry(|models| {
                                models
                                    .pane(pane)
                                    .unwrap()
                                    .id()
                                    .get()
                            });
                        view.read(|client| {
                            let tty = client.tty();
                            assert!(tty.is_dragging());
                            assert!(tty.is_slider_scrolling());
                            assert_eq!(tty.slider_grab(), if top { 3 } else { 1 });
                            assert_eq!(tty.last_mouse_pane(), Some(pane_id));
                            assert_eq!(
                                tty.drag_origin(),
                                Point {
                                    x,
                                    y: 2
                                }
                            );
                            assert!(!tty.drag_started_on_status());
                        });
                    });
                }
            }

            /// Given a drag with handlers and a slider grab, when ended, then all routing state is forgotten.
            #[test]
            fn ending_a_drag_clears_handlers_and_scrollbar_state() {
                // Given
                let core = command_test_support::test_core();
                let mut client = detached_client(&core);
                let tty = client.tty_mut();
                tty.note_drag(
                    mouse_button::MIDDLE,
                    Point {
                        x: 12,
                        y: 7,
                    },
                );
                tty.set_last_mouse_pane(42);
                tty.grab_slider(9);
                tty.set_drag_update(Some(DragAction::CopyUpdate));
                tty.set_drag_release(Some(DragAction::CopyRelease));

                // When
                client
                    .tty_mut()
                    .end_drag();

                // Then
                let tty = client.tty();
                assert!(!tty.is_dragging(), "ended drag retained its button");
                assert!(
                    tty.drag_update()
                        .is_none(),
                    "ended drag retained its update handler"
                );
                assert!(
                    tty.drag_release()
                        .is_none(),
                    "ended drag retained its release handler"
                );
                assert_eq!(tty.last_mouse_pane(), None);
                assert!(!tty.is_slider_scrolling(), "ended drag retained its slider grab");
                assert_eq!(tty.slider_grab(), -1);
            }
        }

        mod pane_hits {
            use soma_config::options::option_def::OptionDef;

            use super::*;

            /// Given an overlay on either side, its track and slider take precedence over the pane body.
            #[test]
            fn overlay_scrollbar_hit_precedes_pane_body_on_both_sides() {
                for scrollbar_position in [ScrollbarPosition::Left, ScrollbarPosition::Right] {
                    // Given
                    let facts = MousePaneFacts {
                        pane_status: PaneStatus::Off,
                        pane_lines: PaneBorderLines::PANE_LINES_NONE,
                        area: Rect {
                            origin: Point {
                                x: 5,
                                y: 2,
                            },
                            size: Size {
                                width: 10,
                                height: 5,
                            },
                        },
                        slider_top: 3,
                        slider_bottom: 4,
                        pane_floating: false,
                        scrollbar_position,
                        scrollbar_overlay: true,
                        scrollbar: (2, 1),
                    };
                    let x = if scrollbar_position == ScrollbarPosition::Left {
                        5
                    } else {
                        14
                    };

                    // When / Then
                    for (y, expected) in [
                        (2, (MouseLocation::ScrollbarUp, 0)),
                        (3, (MouseLocation::ScrollbarSlider, 0)),
                        (4, (MouseLocation::ScrollbarSlider, 1)),
                        (5, (MouseLocation::ScrollbarDown, 0)),
                    ] {
                        assert_eq!(server_client_check_mouse_in_pane(&facts, x, y), expected);
                    }
                    assert_eq!(server_client_check_mouse_in_pane(&facts, 8, 4), (MouseLocation::Pane, 0));
                }
            }

            fn scrollbar_hit(y: u32, expected: Key) {
                with_mouse_target(|core, window, pane, client| {
                    let x = scrollbar_target(core, window, pane, client);
                    let session = ClientView::new(core.client_borrow(), client)
                        .read(Client::session_key)
                        .unwrap();
                    let mut event = mouse_event(x, y, mouse_button::WHEEL_UP);

                    assert_eq!(server_client_check_mouse(core.command_borrow(), client, &mut event), expected);
                    assert_mouse_target(core, &event.m, session, Some(window), Some(pane));
                    assert_eq!(
                        (
                            event
                                .m
                                .offset_x,
                            event
                                .m
                                .offset_y
                        ),
                        (0, 0)
                    );
                    assert!(!ClientView::new(core.client_borrow(), client).read(|client| {
                        client
                            .tty()
                            .is_slider_scrolling()
                    }));
                });
            }

            #[test]
            fn scrollbar_slider_hit_keeps_the_pane_target() {
                scrollbar_hit(2, Key::WHEELUP_SCROLLBAR_SLIDER);
            }

            #[test]
            fn scrollbar_track_above_the_slider_routes_up() {
                scrollbar_hit(0, Key::WHEELUP_SCROLLBAR_UP);
            }

            #[test]
            fn scrollbar_track_below_the_slider_routes_down() {
                scrollbar_hit(3, Key::WHEELUP_SCROLLBAR_DOWN);
            }

            #[test]
            fn split_border_routes_through_the_full_mouse_classifier() {
                use crate::test_fixtures as command_test_support;
                let core = command_test_support::test_core();
                let (window, left, client) = status_drags::status_target(&core, 1, false);
                let session = ClientView::new(core.client_borrow(), client)
                    .read(Client::session_key)
                    .unwrap();
                let border_x = core
                    .mux_borrow()
                    .with_registry(|models| {
                        let pane = models
                            .pane(left)
                            .unwrap();
                        pane.position()
                            .x as u32
                            + pane
                                .size()
                                .width
                    });
                let mut event = mouse_event(border_x, 5, mouse_button::WHEEL_UP);

                assert_eq!(
                    server_client_check_mouse(core.command_borrow(), client, &mut event),
                    Key::WHEELUP_BORDER
                );
                assert_mouse_target(&core, &event.m, session, Some(window), Some(left));
                assert_eq!(
                    (
                        event
                            .m
                            .offset_x,
                        event
                            .m
                            .offset_y
                    ),
                    (0, 0)
                );
            }

            /// Border status control ranges retain their control index through the real mouse classifier.
            #[test]
            fn border_status_range_routes_to_the_same_control_location() {
                use soma_server::layout_fix;
                use soma_ui::redraw::screen_redraw::ScreenRedraw;

                use crate::test_fixtures::root::PaneFixture;

                let fixture = PaneFixture::new(1);
                let core = fixture.core();
                let mux = core.mux_borrow();
                let pane = fixture.pane();
                let client = core
                    .client_borrow()
                    .with_clients(|clients| clients.client_keys()[0]);
                let global_window_options = mux
                    .globals()
                    .global_window_options();
                global_window_options
                    .borrow_mut()
                    .set_number(b"pane-border-status", 1);
                global_window_options
                    .borrow_mut()
                    .set_string(b"pane-border-format", b"#[range=control|3]CONTROL#[norange]", false);
                let window = mux.with_registry(|registry| {
                    registry
                        .pane(pane)
                        .unwrap()
                        .window_key()
                        .unwrap()
                });
                layout_fix::fix_panes(core.server_borrow(), window, None);
                // Border status ranges are recorded only when a redraw draws the pane status line.
                ClientView::new(core.client_borrow(), client)
                    .update(|client| client.request_redraw_of(ClientFlags::REDRAW_WINDOW));
                ScreenRedraw::new(core.ui_borrow()).screen(client);
                assert_eq!(mouse_pane_location(core.command_borrow(), pane, 3, 0), (MouseLocation::Border, 0));
                let mut event = KeyEvent {
                    key: Key::MOUSE,
                    m: MouseEvent {
                        x: 3,
                        y: 0,
                        button: mouse_button::WHEEL_UP,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let location = MouseLocation::Control0 as u64 + 3;
                let expected =
                    Key::from((KeyType::WheelUp as u64) << 32 | location << KEYC_MOUSE_LOCATION_SHIFT);
                assert_eq!(server_client_check_mouse(core.command_borrow(), client, &mut event), expected);
            }

            /// Given a horizontal split, when hit-tested, then body, border and outside remain distinct.
            #[test]
            fn split_body_border_and_outside() {
                use crate::test_fixtures as command_test_support;
                use crate::test_fixtures::root;
                // Given
                let core = command_test_support::test_core();
                let (_, left, _) = root::split_window(&core, 81, 24);
                let global_window_options = core
                    .mux_borrow()
                    .globals()
                    .global_window_options();
                global_window_options
                    .borrow_mut()
                    .set_default(OptionDef::find(b"pane-border-lines").unwrap(), None);

                // When / Then
                for (x, expected) in
                    [(10, MouseLocation::Pane), (40, MouseLocation::Border), (60, MouseLocation::Nowhere)]
                {
                    assert_eq!(mouse_pane_location(core.command_borrow(), left, x, 5), (expected, 0), "x={x}");
                }
            }
        }

        mod classification {
            use super::*;

            /// Given a timeout click, when classified, then its position is retained but pane input is ignored.
            #[test]
            fn timeout_double_click_is_not_forwarded() {
                use crate::test_fixtures as command_test_support;
                // Given
                let core = command_test_support::test_core();
                let mut client = detached_client(&core);
                let event = KeyEvent {
                    key: Key::DOUBLECLICK,
                    m: MouseEvent {
                        x: 12,
                        y: 7,
                        button: mouse_button::MIDDLE | mouse_button::CTRL,
                        ..MouseEvent::default()
                    },
                    ..KeyEvent::default()
                };

                // When
                let classified =
                    classify_mouse_event(core.command_borrow(), &mut client, &event).expect("click was ignored");

                // Then
                assert_eq!(classified.event_type, KeyType::DoubleClick);
                assert_eq!(
                    classified.position,
                    Point {
                        x: 12,
                        y: 7
                    }
                );
                assert_eq!(
                    classified.button,
                    event
                        .m
                        .button
                );
                assert!(classified.ignore, "timeout click would be forwarded to the pane");
            }

            /// Given consecutive presses, when classified through the registry, then click flags advance and restart.
            #[test]
            fn consecutive_presses_advance_then_restart_the_click_sequence() {
                use crate::test_fixtures as command_test_support;
                // Given
                let core = command_test_support::test_core();
                let client_key = test_fixtures::register_test_client(&core, b"clicks");
                let event = KeyEvent {
                    key: Key::MOUSE,
                    m: MouseEvent {
                        button: mouse_button::LEFT,
                        ..MouseEvent::default()
                    },
                    ..KeyEvent::default()
                };
                let view = ClientView::new(core.client_borrow(), client_key);
                for (event_type, click_flags) in [
                    (KeyType::MouseDown, ClientFlags::DOUBLE_CLICK),
                    (KeyType::SecondClick, ClientFlags::TRIPLE_CLICK),
                    (KeyType::TripleClick, ClientFlags::empty()),
                    (KeyType::MouseDown, ClientFlags::DOUBLE_CLICK),
                ] {
                    // When
                    let classified = view
                        .update(|client| classify_mouse_event(core.command_borrow(), client, &event))
                        .unwrap();

                    // Then
                    assert_eq!(classified.event_type, event_type);
                    assert_eq!(
                        view.read(
                            |client| client.flags() & (ClientFlags::DOUBLE_CLICK | ClientFlags::TRIPLE_CLICK)
                        ),
                        click_flags,
                        "click sequence flags changed"
                    );
                }
            }

            /// Given wheel reports during a drag, when classified, then the wheel wins and the drag state survives.
            #[test]
            fn wheel_reports_preserve_the_active_drag() {
                use crate::test_fixtures as command_test_support;
                // Given
                let core = command_test_support::test_core();
                let mut client = detached_client(&core);
                client
                    .tty_mut()
                    .note_drag(mouse_button::MIDDLE, Point::default());
                for (button, event_type) in
                    [(mouse_button::WHEEL_UP, KeyType::WheelUp), (mouse_button::WHEEL_DOWN, KeyType::WheelDown)]
                {
                    let event = KeyEvent {
                        key: Key::MOUSE,
                        m: MouseEvent {
                            button: button | mouse_button::SHIFT,
                            ..MouseEvent::default()
                        },
                        ..KeyEvent::default()
                    };

                    // When
                    let classified = classify_mouse_event(core.command_borrow(), &mut client, &event)
                        .expect("wheel was ignored");

                    // Then
                    assert_eq!(classified.event_type, event_type);
                    assert_eq!(
                        classified.button,
                        event
                            .m
                            .button
                    );
                    assert_eq!(
                        client
                            .tty()
                            .drag_button(),
                        2,
                        "wheel ended the drag"
                    );
                }
            }

            /// Given a first drag report, when classified, then the previous position and button start the drag.
            #[test]
            fn drag_start_uses_the_previous_report() {
                use crate::test_fixtures as command_test_support;
                // Given
                let core = command_test_support::test_core();
                let mut client = detached_client(&core);
                client
                    .tty_mut()
                    .set_drag_started_on_status(true);
                let event = KeyEvent {
                    key: Key::MOUSE,
                    m: MouseEvent {
                        x: 12,
                        y: 7,
                        last_x: 10,
                        last_y: 5,
                        button: mouse_button::DRAG | mouse_button::LEFT,
                        last_button: mouse_button::MIDDLE,
                        ..MouseEvent::default()
                    },
                    ..KeyEvent::default()
                };

                // When
                let classified =
                    classify_mouse_event(core.command_borrow(), &mut client, &event).expect("drag was ignored");

                // Then
                assert_eq!(classified.event_type, KeyType::MouseDrag);
                assert_eq!(
                    classified.position,
                    Point {
                        x: 10,
                        y: 5
                    }
                );
                assert_eq!(classified.button, mouse_button::MIDDLE);
                assert!(
                    !client
                        .tty()
                        .drag_started_on_status(),
                    "new drag retained the previous status origin"
                );
            }

            #[test]
            fn status_drag_updates_classify_at_the_saved_screen_origin() {
                use crate::test_fixtures as command_test_support;
                let core = command_test_support::test_core();
                let mut client = detached_client(&core);
                let origin = Point {
                    x: 10,
                    y: 23,
                };
                client
                    .tty_mut()
                    .set_drag_started_on_status(true);
                client
                    .tty_mut()
                    .note_drag(mouse_button::LEFT, origin);
                let event = KeyEvent {
                    key: Key::MOUSE,
                    m: MouseEvent {
                        x: 18,
                        y: 10,
                        last_x: 16,
                        last_y: 12,
                        button: mouse_button::DRAG | mouse_button::CTRL,
                        ..MouseEvent::default()
                    },
                    ..KeyEvent::default()
                };
                let classified = classify_mouse_event(core.command_borrow(), &mut client, &event).unwrap();
                assert_eq!(classified.position, origin);
                assert_eq!(
                    classified.button,
                    event
                        .m
                        .button
                );
                assert_eq!(
                    (
                        event
                            .m
                            .x,
                        event
                            .m
                            .y
                    ),
                    (18, 10),
                    "raw handler coordinates changed"
                );
            }

            /// Given an active drag without movement, when classified, then no duplicate update is dispatched.
            #[test]
            fn stationary_drag_has_no_event() {
                use crate::test_fixtures as command_test_support;
                // Given
                let core = command_test_support::test_core();
                let mut client = detached_client(&core);
                client
                    .tty_mut()
                    .note_drag(mouse_button::LEFT, Point::default());
                let event = KeyEvent {
                    key: Key::MOUSE,
                    m: MouseEvent {
                        x: 10,
                        y: 5,
                        last_x: 10,
                        last_y: 5,
                        button: mouse_button::DRAG | mouse_button::LEFT,
                        ..MouseEvent::default()
                    },
                    ..KeyEvent::default()
                };

                // When / Then
                assert_eq!(classify_mouse_event(core.command_borrow(), &mut client, &event), None);
            }

            /// Given an SGR release, when classified, then its button overrides the previous report's button.
            #[test]
            fn sgr_release_preserves_its_button_and_modifiers() {
                use crate::test_fixtures as command_test_support;
                // Given
                let core = command_test_support::test_core();
                let mut client = detached_client(&core);
                let event = KeyEvent {
                    key: Key::MOUSE,
                    m: MouseEvent {
                        button: 3,
                        last_button: mouse_button::LEFT,
                        sgr_type: Some(b'm'),
                        sgr_button: mouse_button::MIDDLE | mouse_button::CTRL,
                        ..MouseEvent::default()
                    },
                    ..KeyEvent::default()
                };

                // When
                let classified = classify_mouse_event(core.command_borrow(), &mut client, &event)
                    .expect("release was ignored");

                // Then
                assert_eq!(classified.event_type, KeyType::MouseUp);
                assert_eq!(classified.button, mouse_button::MIDDLE | mouse_button::CTRL);
            }
        }

        mod resolved_keys {
            use super::*;

            #[test]
            fn pane_motion_follows_focus_only_when_enabled() {
                use crate::test_fixtures as command_test_support;
                for enabled in [false, true] {
                    let core = command_test_support::test_core();
                    dispatch_witnesses::default_options(&core);
                    let (window, left, client) = status_drags::status_target(&core, 1, false);
                    let mux = core.mux_borrow();
                    let right = mux.with_registry(|models| {
                        models
                            .window(window)
                            .unwrap()
                            .pane_keys()
                            .find(|key| *key != left)
                            .unwrap()
                    });
                    mux.globals()
                        .global_session_options()
                        .borrow_mut()
                        .set_number(b"focus-follows-mouse", i64::from(enabled));
                    mux.globals()
                        .global_options()
                        .borrow_mut()
                        .set_number(b"focus-events", 0);
                    let session = ClientView::new(core.client_borrow(), client)
                        .read(Client::session_key)
                        .unwrap();
                    let selected = mux.with_registry(|models| {
                        models
                            .session(session)
                            .unwrap()
                            .current_key()
                    });
                    let mut event = mouse_event(40, 5, mouse_button::DRAG | 3);
                    event
                        .m
                        .sgr_type = Some(b'M');
                    event
                        .m
                        .sgr_button = mouse_button::DRAG | 3;

                    assert_eq!(
                        server_client_check_mouse(core.command_borrow(), client, &mut event),
                        Key::MOUSEMOVE_PANE
                    );
                    assert_mouse_target(&core, &event.m, session, Some(window), Some(right));
                    assert_eq!(
                        mux.with_registry(|models| models
                            .window(window)
                            .unwrap()
                            .active_key()),
                        Some(if enabled { right } else { left })
                    );
                    assert_eq!(
                        mux.with_registry(|models| models
                            .session(session)
                            .unwrap()
                            .current_key()),
                        selected
                    );
                    assert!(
                        !event
                            .m
                            .ignore
                    );
                }
            }

            #[test]
            fn raw_modifier_bits_are_preserved_in_the_resolved_key() {
                with_mouse_target(|core, window, pane, client| {
                    let session = ClientView::new(core.client_borrow(), client)
                        .read(Client::session_key)
                        .unwrap();
                    for (raw, modifiers) in [
                        (0, KeyModifiers::empty()),
                        (mouse_button::META, KeyModifiers::META),
                        (mouse_button::CTRL, KeyModifiers::CTRL),
                        (mouse_button::SHIFT, KeyModifiers::SHIFT),
                        (
                            mouse_button::META | mouse_button::CTRL | mouse_button::SHIFT,
                            KeyModifiers::META | KeyModifiers::CTRL | KeyModifiers::SHIFT,
                        ),
                    ] {
                        let mut event = mouse_event(2, 1, 3);
                        event
                            .m
                            .sgr_type = Some(b'm');
                        event
                            .m
                            .sgr_button = mouse_button::MIDDLE | raw;

                        let key = server_client_check_mouse(core.command_borrow(), client, &mut event);
                        assert_eq!(key, Key::MOUSEUP2_PANE | modifiers);
                        assert_mouse_target(core, &event.m, session, Some(window), Some(pane));
                    }
                });
            }

            #[test]
            fn double_click_keeps_its_button_location_and_ignore_flag() {
                with_mouse_target(|core, window, pane, client| {
                    let session = ClientView::new(core.client_borrow(), client)
                        .read(Client::session_key)
                        .unwrap();
                    let mut event = mouse_event(2, 1, mouse_button::MIDDLE);
                    assert_eq!(
                        server_client_check_mouse(core.command_borrow(), client, &mut event),
                        Key::MOUSEDOWN2_PANE
                    );
                    assert_eq!(
                        server_client_check_mouse(core.command_borrow(), client, &mut event),
                        Key::SECONDCLICK2_PANE
                    );
                    event.key = Key::DOUBLECLICK;

                    assert_eq!(
                        server_client_check_mouse(core.command_borrow(), client, &mut event),
                        Key::DOUBLECLICK2_PANE
                    );
                    assert_mouse_target(core, &event.m, session, Some(window), Some(pane));
                    assert!(
                        event
                            .m
                            .ignore
                    );
                });
            }

            #[test]
            fn third_matching_press_returns_a_triple_click_key() {
                with_mouse_target(|core, window, pane, client| {
                    let view = ClientView::new(core.client_borrow(), client);
                    let session = view
                        .read(Client::session_key)
                        .unwrap();
                    let mut event = mouse_event(2, 1, mouse_button::MIDDLE);
                    for expected in [Key::MOUSEDOWN2_PANE, Key::SECONDCLICK2_PANE, Key::TRIPLECLICK2_PANE] {
                        assert_eq!(
                            server_client_check_mouse(core.command_borrow(), client, &mut event),
                            expected
                        );
                        assert_mouse_target(core, &event.m, session, Some(window), Some(pane));
                        assert!(
                            !event
                                .m
                                .ignore
                        );
                    }
                    assert_eq!(
                        view.read(
                            |client| client.flags() & (ClientFlags::DOUBLE_CLICK | ClientFlags::TRIPLE_CLICK)
                        ),
                        ClientFlags::empty()
                    );
                });
            }
        }
    }

    use bstr::{BStr, BString};

    use super::*;
    use crate::test_fixtures::root::clients as test_fixtures;

    fn mouse_event(x: u32, y: u32, button: u32) -> KeyEvent {
        KeyEvent {
            key: Key::MOUSE,
            m: MouseEvent {
                x,
                y,
                button,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn assert_mouse_target(
        core: &CommandFixture,
        mouse: &MouseEvent,
        session: SessionKey,
        window: Option<WindowKey>,
        pane: Option<PaneKey>,
    ) {
        core.mux_borrow()
            .with_registry(|models| {
                assert_eq!(
                    mouse.session_id,
                    Some(
                        models
                            .session(session)
                            .unwrap()
                            .id()
                    )
                );
                assert_eq!(
                    mouse.window_id,
                    window.map(|key| models
                        .window(key)
                        .unwrap()
                        .id())
                );
                assert_eq!(
                    mouse.pane_id,
                    pane.map(|key| models
                        .pane(key)
                        .unwrap()
                        .id())
                );
            });
    }

    fn with_mouse_target(test: impl FnOnce(&CommandFixture, WindowKey, PaneKey, ClientKey)) {
        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let core = command_test_support::test_core();
        let (window, pane, client) = dispatch_witnesses::attached_target(&core);
        test(&core, window, pane, client);
    }

    /// Uses the drawn slider cache and reserved scrollbar columns, just as a real hit does.
    fn scrollbar_target(core: &CommandFixture, window: WindowKey, pane: PaneKey, client: ClientKey) -> u32 {
        use soma_mux::window::appearance::ScrollbarMode;
        use soma_server::layout_fix;
        use soma_ui::mode::copy::copy_mode_state::CopyModeState;
        use soma_ui::mode::copy::mode::{self, WINDOW_VIEW_MODE};
        use soma_ui::redraw::screen_redraw::ScreenRedraw;

        use crate::mode::entry::ModeEntry;

        core.mux_borrow()
            .with_registry_mut(|models| {
                models
                    .window_mut(window)
                    .unwrap()
                    .set_scrollbar(ScrollbarMode::On, ScrollbarPosition::Right);
            });
        layout_fix::fix_panes(core.server_borrow(), window, None);
        let ui = core.ui_borrow();
        assert!(ModeEntry::new(core.command_borrow()).set_pane(pane, None, &WINDOW_VIEW_MODE, None, None, None));
        for _ in 0..10 {
            mode::window_copy_add(ui, pane, false, |line| line.bytes(b"line"));
        }
        Modes::new(ui)
            .with_current(pane, |context| {
                let state = context.state::<CopyModeState>();
                let mut state = state.borrow_mut();
                // Start from the newest line wherever appending left the viewport, then scroll three lines back.
                state.scrollbar_scroll(-100);
                state.scrollbar_scroll(3);
                assert_eq!(state.current_offset(), (2, 5));
            })
            .unwrap();
        ScreenRedraw::new(ui).pane_scrollbar(client, pane);
        assert_eq!(
            ui.with_pane_ui(pane, |ui| ui.scrollbar_slider()),
            Some((1, 2)),
            "real view history must produce the hit-test slider"
        );
        core.mux_borrow()
            .with_registry(|models| {
                let pane = models
                    .pane(pane)
                    .unwrap();
                pane.position()
                    .x as u32
                    + pane
                        .size()
                        .width
                    + pane
                        .scrollbar_style()
                        .scrollbar_pad() as u32
            })
    }

    pub(crate) mod dispatch_witnesses {
        use std::os::unix::net::UnixStream;
        use std::rc::Rc;

        use soma_command::queue::queues::cmdq_next;
        use soma_config::options::schema::OptionScope;
        use soma_config::options::table::OPTIONS_TABLE;
        use soma_kernel::model_key::WindowKey;
        use soma_mux::layout::layout_tree;
        use soma_mux::spawn;
        use soma_runtime::native_endpoint::native_endpoint::NativeEndpoint;
        use soma_server::{layout_fix, pane_create, session_links, terminal_viewport, window_lifecycle};
        use soma_tty::client_tty::tty::DragAction;
        use soma_ui::prompt::continuation::PromptContinuation;

        use super::*;

        /// Installs the non-command defaults needed by dispatch and its focus/redraw effects.
        pub(super) fn default_options(core: &CommandFixture) {
            let globals = core
                .mux_borrow()
                .globals();
            for definition in OPTIONS_TABLE {
                if definition
                    .kind
                    .is_command()
                {
                    continue;
                }
                let store = if definition
                    .scope
                    .contains(OptionScope::SERVER)
                {
                    globals.global_options()
                } else if definition
                    .scope
                    .contains(OptionScope::SESSION)
                {
                    globals.global_session_options()
                } else {
                    globals.global_window_options()
                };
                store
                    .borrow_mut()
                    .set_default(definition, None);
            }
        }

        /// Creates an attached input target with real geometry and the non-command option defaults.
        pub(super) fn attached_target(core: &CommandFixture) -> (WindowKey, PaneKey, ClientKey) {
            default_options(core);
            let mux = core.mux_borrow();
            let window = window_lifecycle::create_window(core.server_borrow(), 20, 5, 0, 0);
            let pane = pane_create::add_pane(core.server_borrow(), window, None, 0, Default::default());
            layout_fix::init(core.server_borrow(), window, pane);
            mux.with_registry_mut(|models| {
                models
                    .window_mut(window)
                    .unwrap()
                    .set_active(Some(pane));
            });
            let session = test_fixtures::session(core, b"dispatch");
            let link = session_links::attach(core.server_borrow(), session, window, 0).unwrap();
            mux.with_registry_mut(|models| {
                models
                    .session_mut(session)
                    .unwrap()
                    .set_current_key(Some(link))
            });
            let client = test_fixtures::register_test_client_with_flags_and_session(
                core,
                b"dispatch",
                ClientFlags::TERMINAL,
                Some(session),
            );
            ClientView::new(core.client_borrow(), client).update(|client| {
                client
                    .tty_mut()
                    .set_size(
                        Size {
                            width: 20,
                            height: 5,
                        },
                        Size::default(),
                    );
            });
            install_terminal(core, client);
            terminal_viewport::update_client(core.server_borrow(), client);
            ClientView::new(core.client_borrow(), client).set_key_table(None);
            (window, pane, client)
        }

        /// Retains a real application sink so capture and queued forwarding have observable byte counts.
        fn application_sink(core: &CommandFixture, pane: PaneKey) -> UnixStream {
            let (writer, reader) = UnixStream::pair().unwrap();
            core.mux_borrow()
                .with_pane_process_mut(pane, |record| {
                    record
                        .io_mut()
                        .install_endpoint(NativeEndpoint::create(writer.into(), true, true));
                });
            reader
        }

        mod key_tables {
            use soma_command::parser;
            use soma_emulator::screen::screen::ScreenMode;
            use soma_kernel::mouse::MouseEvent;
            use soma_runtime::runtime_startup;

            use super::*;
            use crate::test_fixtures as command_test_support;
            use crate::test_fixtures::IoFixture;

            struct DispatchFixture {
                core: Rc<CommandFixture>,
                driver: IoFixture,
                pane: PaneKey,
                client: ClientKey,
                _application: UnixStream,
            }

            /// Reuses the attached target and keeps its endpoint alive without servicing away pending bytes.
            fn with_dispatch(test: impl FnOnce(&mut DispatchFixture)) {
                let runtime = runtime_startup::build_current_thread().unwrap();
                let _entered = runtime.enter();
                let owner = command_test_support::test_core();
                let core = owner.shared_state();
                let driver = IoFixture::start(owner).unwrap();
                let (_, pane, client) = attached_target(&core);
                let application = application_sink(&core, pane);
                let globals = core
                    .mux_borrow()
                    .globals();
                let options = globals.global_session_options();
                options
                    .borrow_mut()
                    .set_number(b"assume-paste-time", 0);
                options
                    .borrow_mut()
                    .set_number(b"repeat-time", 500);
                options
                    .borrow_mut()
                    .set_number(b"initial-repeat-time", 0);
                options
                    .borrow_mut()
                    .set_string(b"@hit", b"none", false);
                let server_options = globals.global_options();
                server_options
                    .borrow_mut()
                    .set_number(b"prefix-timeout", 0);
                test(&mut DispatchFixture {
                    core,
                    driver,
                    pane,
                    client,
                    _application: application,
                });
            }

            impl DispatchFixture {
                fn view(&self) -> ClientView<'_> {
                    ClientView::new(
                        self.core
                            .client_borrow(),
                        self.client,
                    )
                }

                fn session_number(&self, name: &[u8], value: i64) {
                    let globals = self
                        .core
                        .mux_borrow()
                        .globals();
                    let options = globals.global_session_options();
                    options
                        .borrow_mut()
                        .set_number(name, value);
                }

                fn bind(&self, table: &[u8], key: Key, repeat: bool, hit: &str) {
                    let command = format!("set-option -g @hit {hit}");
                    let list = parser::entry::parse(
                        self.core
                            .command_borrow(),
                        command.as_bytes(),
                        None,
                    )
                    .unwrap();
                    let bindings = self
                        .core
                        .client_borrow()
                        .bindings();
                    bindings.add(
                        self.core
                            .format_borrow()
                            .characters(),
                        table,
                        key,
                        None,
                        repeat,
                        Some(list),
                    );
                }

                fn dispatch(&self, key: Key) {
                    self.dispatch_event(KeyEvent {
                        key,
                        ..Default::default()
                    });
                }

                fn dispatch_event(&self, mut event: KeyEvent) {
                    let admission = self
                        .core
                        .client_borrow()
                        .admission();
                    let item = admission.append(
                        Some(self.client),
                        command_test_support::empty_command(
                            self.core
                                .client_borrow(),
                        ),
                    );
                    event.client = Some(self.client);
                    assert_eq!(
                        server_client_key_callback(
                            self.core
                                .command_borrow(),
                            item,
                            event
                        )
                        .unwrap(),
                        QueueFlow::Normal
                    );
                }

                fn assert_outcome(
                    &mut self,
                    table: &[u8],
                    repeating: bool,
                    hit: &[u8],
                    bytes: usize,
                    queued: u32,
                ) {
                    self.view()
                        .read(|client| {
                            let selected = client
                                .key_table()
                                .unwrap()
                                .table();
                            assert_eq!(selected.name(), table);
                            assert_eq!(
                                client
                                    .flags()
                                    .contains(ClientFlags::REPEAT),
                                repeating
                            );
                        });
                    assert_eq!(
                        self.core
                            .mux_borrow()
                            .with_pane_process(self.pane, |record| {
                                let endpoint = record
                                    .io()
                                    .endpoint()
                                    .unwrap();
                                endpoint.pending_write_bytes()
                            }),
                        Some(bytes),
                        "unexpected bytes forwarded to the application"
                    );
                    assert_eq!(
                        self.core
                            .options(OptionOwner::GlobalSession)
                            .string(b"@hit"),
                        b"none",
                        "binding commands must be queued, not run inline"
                    );
                    assert_eq!(
                        cmdq_next(
                            self.core
                                .command_borrow(),
                            Some(self.client),
                            &mut self
                                .driver
                                .io_context()
                        ),
                        1 + queued,
                        "expected the anchor plus the selected binding only"
                    );
                    assert_eq!(
                        self.core
                            .options(OptionOwner::GlobalSession)
                            .string(b"@hit"),
                        hit
                    );
                }
            }

            #[test]
            fn prefix_in_root_switches_tables_without_running_a_binding() {
                with_dispatch(|fixture| {
                    // Given a root binding shadowed by the configured prefix.
                    let key = Key::from_char('p');
                    fixture.session_number(b"prefix", u64::from(key) as i64);
                    fixture.bind(b"root", key, false, "root");

                    // When
                    fixture.dispatch(key);

                    // Then
                    fixture.assert_outcome(b"prefix", false, b"none", 0, 0);
                });
            }

            #[test]
            fn prefix2_in_root_switches_tables_without_running_a_binding() {
                with_dispatch(|fixture| {
                    // Given
                    let key = Key::from_char('q');
                    fixture.session_number(b"prefix2", u64::from(key) as i64);
                    fixture.bind(b"root", key, false, "root");

                    // When
                    fixture.dispatch(key);

                    // Then
                    fixture.assert_outcome(b"prefix", false, b"none", 0, 0);
                });
            }

            #[test]
            fn missing_binding_in_both_tables_consumes_a_nonrepeating_key() {
                with_dispatch(|fixture| {
                    // Given
                    fixture
                        .view()
                        .set_key_table(Some(b"prefix"));

                    // When
                    fixture.dispatch(Key::from_char('x'));

                    // Then: falling out of a non-default table does not type into the pane.
                    fixture.assert_outcome(b"root", false, b"none", 0, 0);
                });
            }

            #[test]
            fn missing_default_binding_forwards_the_key_to_the_pane() {
                with_dispatch(|fixture| {
                    // Given an empty root table and a writable application endpoint.
                    // When
                    fixture.dispatch(Key::from_char('x'));

                    // Then
                    fixture.assert_outcome(b"root", false, b"none", 1, 0);
                });
            }

            #[test]
            fn missing_binding_while_repeating_clears_repeat_and_forwards_after_retry() {
                with_dispatch(|fixture| {
                    for (index, table) in [b"root".as_slice(), b"prefix"]
                        .into_iter()
                        .enumerate()
                    {
                        // Given no matching binding, whether already in root or still in prefix.
                        fixture
                            .view()
                            .set_key_table(Some(table));
                        fixture
                            .view()
                            .update(|client| client.set_repeating(true));

                        // When
                        fixture.dispatch(Key::from_char('x'));

                        // Then: repeat resets the first-table marker so this key reaches the application.
                        fixture.assert_outcome(b"root", false, b"none", index + 1, 0);
                    }
                });
            }

            #[test]
            fn unbound_mouse_moves_forward_without_leaving_the_current_table() {
                with_dispatch(|fixture| {
                    for (index, key) in [
                        Key::MOUSEMOVE_PANE,
                        Key::MOUSEMOVE_STATUS,
                        Key::MOUSEMOVE_STATUS_LEFT,
                        Key::MOUSEMOVE_STATUS_RIGHT,
                        Key::MOUSEMOVE_STATUS_DEFAULT,
                        Key::MOUSEMOVE_BORDER,
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        // Given application mouse tracking and a root binding that must not be retried.
                        fixture.session_number(b"mouse", 1);
                        fixture.bind(b"root", key, false, "root");
                        fixture
                            .view()
                            .set_key_table(Some(b"prefix"));
                        fixture
                            .view()
                            .update(|client| client.set_repeating(true));
                        let mux = fixture
                            .core
                            .mux_borrow();
                        mux.screens()
                            .with_pane_mut(fixture.pane, |screens| {
                                screens
                                    .base_mut()
                                    .insert_mode(ScreenMode::MOUSE_ALL);
                            })
                            .unwrap();
                        let pane_id = mux.with_registry(|models| {
                            models
                                .pane(fixture.pane)
                                .unwrap()
                                .id()
                        });

                        // When a preclassified movement key has no binding in the current table.
                        fixture.dispatch_event(KeyEvent {
                            key,
                            m: MouseEvent {
                                pane_id: Some(pane_id),
                                button: mouse_button::DRAG | 3,
                                last_button: 3,
                                x: 2,
                                y: 1,
                                ..Default::default()
                            },
                            ..Default::default()
                        });

                        // Then
                        fixture.assert_outcome(b"prefix", true, b"none", 6 * (index + 1), 0);
                    }
                });
            }

            #[test]
            fn capture_all_keys_bypasses_a_matching_key_binding() {
                with_dispatch(|fixture| {
                    // Given a live, modeless pane capturing keyboard input.
                    let key = Key::from_char('x');
                    fixture.bind(b"prefix", key, false, "bound");
                    fixture
                        .view()
                        .set_key_table(Some(b"prefix"));
                    fixture
                        .core
                        .mux_borrow()
                        .with_registry_mut(|models| {
                            models
                                .pane_mut(fixture.pane)
                                .unwrap()
                                .insert_flags(PaneFlags::CAPTUREALLKEYS);
                        });

                    // When
                    fixture.dispatch(key);

                    // Then
                    fixture.assert_outcome(b"prefix", false, b"none", 1, 0);
                });
            }

            #[test]
            fn focus_events_bypass_matching_key_bindings() {
                with_dispatch(|fixture| {
                    for key in [Key::FOCUS_IN, Key::FOCUS_OUT] {
                        // Given exact and Any bindings, neither of which may consume focus events.
                        fixture.bind(b"prefix", key, false, "focus");
                        fixture.bind(b"prefix", Key::ANY, false, "any");
                        fixture
                            .view()
                            .set_key_table(Some(b"prefix"));

                        // When
                        fixture.dispatch(key);

                        // Then: focus keys are ignored by the application key encoder, not bound commands.
                        fixture.assert_outcome(b"prefix", false, b"none", 0, 0);
                    }
                });
            }

            #[test]
            fn bracket_paste_sends_event_bytes_instead_of_dispatching_the_key() {
                with_dispatch(|fixture| {
                    // Given bracket paste active over a bound key.
                    let key = Key::from_char('x');
                    fixture.bind(b"prefix", key, false, "bound");
                    fixture
                        .view()
                        .set_key_table(Some(b"prefix"));
                    assert!(
                        !fixture
                            .view()
                            .update(|client| {
                                client.is_bracket_paste(
                                    fixture
                                        .core
                                        .client_borrow(),
                                    Key::PASTE_START,
                                )
                            })
                    );

                    // When
                    fixture.dispatch_event(KeyEvent {
                        key,
                        bytes: Rc::from(b"pasted".as_slice()),
                        ..Default::default()
                    });

                    // Then
                    fixture.assert_outcome(b"prefix", false, b"none", 6, 0);
                });
            }

            #[test]
            fn assumed_paste_sends_event_bytes_instead_of_dispatching_the_key() {
                with_dispatch(|fixture| {
                    // Given inferred paste already active and a preceding key within the one-second threshold.
                    let key = Key::from_char('x');
                    fixture.bind(b"prefix", key, false, "bound");
                    fixture
                        .view()
                        .set_key_table(Some(b"prefix"));
                    fixture.session_number(b"assume-paste-time", 1000);
                    fixture
                        .view()
                        .update(|client| {
                            client.apply_flags(ClientFlags::ASSUME_PASTING, ClientFlags::empty());
                            client.record_key_activity(Timestamp::now());
                        });

                    // When
                    fixture.dispatch_event(KeyEvent {
                        key,
                        bytes: Rc::from(b"inferred".as_slice()),
                        ..Default::default()
                    });

                    // Then
                    fixture.assert_outcome(b"prefix", false, b"none", 8, 0);
                });
            }

            #[test]
            fn read_only_client_drops_an_unbound_key_before_pane_forwarding() {
                with_dispatch(|fixture| {
                    // Given
                    fixture
                        .view()
                        .update(|client| {
                            client.apply_flags(ClientFlags::READ_ONLY, ClientFlags::empty());
                        });

                    // When
                    fixture.dispatch(Key::from_char('x'));

                    // Then
                    fixture.assert_outcome(b"root", false, b"none", 0, 0);
                });
            }

            #[test]
            fn read_only_client_drops_paste_bytes_before_pane_forwarding() {
                with_dispatch(|fixture| {
                    // Given
                    fixture
                        .view()
                        .update(|client| {
                            client.apply_flags(ClientFlags::READ_ONLY, ClientFlags::empty());
                            assert!(
                                !client.is_bracket_paste(
                                    fixture
                                        .core
                                        .client_borrow(),
                                    Key::PASTE_START
                                )
                            );
                        });

                    // When
                    fixture.dispatch_event(KeyEvent {
                        key: Key::from_char('x'),
                        bytes: Rc::from(b"dropped".as_slice()),
                        ..Default::default()
                    });

                    // Then
                    fixture.assert_outcome(b"root", false, b"none", 0, 0);
                });
            }
        }

        /// C server-client.c:1688–1705: capture-all wins over menu, and menu wins over the status prompt.
        #[test]
        fn capture_all_then_menu_then_prompt_handle_the_same_key() {
            use soma_kernel::border::BoxLines;
            use soma_server::window_menu::display_menu;
            use soma_ui::overlay::menu::{Menu, MenuDisplayOptions, MenuFlags, MenuItemSpec};
            use soma_ui::prompt::prompt_flags::PromptFlags;
            use soma_ui::prompt::prompt_kind::PromptKind;
            use soma_ui::status::prompt_spec::StatusPromptSpec;

            use crate::prompt::command_prompt::set_status_prompt;

            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let owner = command_test_support::test_core();
            let core = owner.shared_state();
            let mut driver = command_test_support::IoFixture::start(owner).unwrap();
            let ui = core.ui_borrow();
            let mux = core.mux_borrow();
            let (window, pane, client) = attached_target(&core);
            let _sink = application_sink(&core, pane);
            let options = mux
                .globals()
                .global_session_options();
            options
                .borrow_mut()
                .set_string(b"@trace", b"", false);
            set_status_prompt(
                core.command_borrow(),
                client,
                StatusPromptSpec {
                    target: None,
                    message: None,
                    input: None,
                    flags: PromptFlags::KEY | PromptFlags::NO_FORMAT,
                    kind: PromptKind::PROMPT_TYPE_COMMAND,
                },
                confirmation(&core, client, b'x', b"set-option -ag @trace prompt,"),
                None,
            );
            let mut menu = Menu::new(mux.widths(), b"");
            menu.add_item(
                core.ui_borrow(),
                MenuItemSpec {
                    name: b"choose",
                    key: Key::from_char('x'),
                    command: Some(b"set-option -ag @trace menu,"),
                },
                None,
                client,
                None,
            );
            assert_eq!(
                display_menu(
                    core.server_borrow(),
                    menu,
                    client,
                    MenuDisplayOptions {
                        flags: MenuFlags::NO_MOUSE,
                        starting_choice: 0,
                        event: None,
                        position: Point::default(),
                        lines: BoxLines::BOX_LINES_NONE,
                        styles: [None; 3],
                        target: None,
                        callback: None,
                    }
                ),
                Some(())
            );
            mux.with_registry_mut(|models| {
                models
                    .pane_mut(pane)
                    .unwrap()
                    .insert_flags(PaneFlags::CAPTUREALLKEYS)
            });
            let event = KeyEvent {
                key: Key::from_char('x'),
                ..KeyEvent::default()
            };

            assert_eq!(server_client_handle_key(core.command_borrow(), client, event.clone(), None), None);
            assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 0);
            assert_eq!(
                core.options(OptionOwner::GlobalSession)
                    .string(b"@trace"),
                b""
            );
            assert!(
                ui.with_window_ui(window, |ui| ui
                    .menu()
                    .is_some())
                    .unwrap()
            );
            assert_eq!(
                mux.with_pane_process(pane, |record| record
                    .io()
                    .endpoint()
                    .unwrap()
                    .pending_write_bytes()),
                Some(1)
            );

            mux.with_registry_mut(|models| {
                models
                    .pane_mut(pane)
                    .unwrap()
                    .remove_flags(PaneFlags::CAPTUREALLKEYS)
            });
            assert_eq!(server_client_handle_key(core.command_borrow(), client, event.clone(), None), None);
            assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 1);
            assert_eq!(
                core.options(OptionOwner::GlobalSession)
                    .string(b"@trace"),
                b"menu,"
            );
            assert!(
                ui.with_client_view(client, |client| {
                    client
                        .prompt()
                        .is_some()
                })
                .unwrap()
            );
            assert_eq!(server_client_handle_key(core.command_borrow(), client, event, None), None);
            assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 1);
            assert_eq!(
                core.options(OptionOwner::GlobalSession)
                    .string(b"@trace"),
                b"menu,prompt,"
            );
            assert_eq!(
                ui.with_client_view(client, |view| view
                    .prompt()
                    .is_none()),
                Some(true)
            );
            assert_eq!(
                mux.with_pane_process(pane, |record| record
                    .io()
                    .endpoint()
                    .unwrap()
                    .pending_write_bytes()),
                Some(1)
            );
        }

        /// Uses the same closed continuation as confirm-before while keeping command effects observable.
        fn confirmation(
            core: &CommandFixture,
            client: ClientKey,
            confirm_key: u8,
            text: &[u8],
        ) -> PromptContinuation {
            use soma_command::parser::entry;
            use soma_ui::prompt::continuation::ConfirmBeforeState;

            PromptContinuation::Confirm {
                client,
                state: ConfirmBeforeState {
                    item: None,
                    cmdlist: entry::parse(core.command_borrow(), text, None).unwrap(),
                    confirm_key,
                    default_yes: false,
                },
            }
        }

        /// Given a dismissible message, prompt input observes it cleared before its callback runs.
        #[test]
        fn message_is_cleared_before_status_prompt_input() {
            use soma_command::command_borrow::CommandBorrow;
            use soma_command::queue::executor::Executor;
            use soma_runtime::runtime_startup;
            use soma_ui::prompt::prompt::{PromptKeyResult, PromptResult};
            use soma_ui::prompt::prompt_flags::PromptFlags;
            use soma_ui::prompt::prompt_input::PromptFire;
            use soma_ui::prompt::prompt_kind::PromptKind;
            use soma_ui::status::prompt_spec::StatusPromptSpec;
            use soma_ui::status::status_line;
            use soma_ui::status::view::StatusView;

            use crate::prompt::command_prompt::set_status_prompt;
            use crate::test_fixtures::mock;

            fn observe(
                command: CommandBorrow<'_>,
                client: Option<ClientKey>,
                fire: &mut PromptFire,
            ) -> PromptResult {
                assert_eq!(
                    command
                        .ui()
                        .with_client_view(client.unwrap(), |view| view
                            .message_string()
                            .is_none()),
                    Some(true)
                );
                assert!(fire.key == PromptKeyResult::PROMPT_KEY_CLOSE);
                let options = command
                    .mux()
                    .globals()
                    .global_session_options();
                options
                    .borrow_mut()
                    .set_string(b"@input", b"seen", false);
                mock::prompt_input(command, client, fire)
            }
            static EXECUTOR: Executor =
                Executor::new(mock::command, mock::continuation, mock::file_event, observe);
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let core = CommandFixture::with_executor(&EXECUTOR);
            let (_, _, client) = attached_target(&core);
            set_status_prompt(
                core.command_borrow(),
                client,
                StatusPromptSpec {
                    target: None,
                    message: None,
                    input: None,
                    flags: PromptFlags::KEY,
                    kind: PromptKind::PROMPT_TYPE_COMMAND,
                },
                confirmation(&core, client, b'y', b"set-option -g @accepted yes"),
                None,
            );
            status_line::status_message_set(
                core.ui_borrow(),
                Some(client),
                Some(-1),
                false,
                false,
                false,
                |message| message.bytes(b"dismiss"),
            );
            let event = KeyEvent {
                key: Key::from_char('x'),
                ..Default::default()
            };

            // When
            let queued = server_client_handle_key(core.command_borrow(), client, event, None);

            // Then
            assert_eq!(queued, None);
            assert_eq!(
                core.options(OptionOwner::GlobalSession)
                    .string(b"@input"),
                b"seen"
            );
            StatusView::new(core.ui_borrow()).clear_prompt(client);
        }

        /// Enter and Escape each release the pane prompt and synchronously publish exactly one closed notice.
        #[test]
        fn enter_and_escape_close_a_pane_prompt_once() {
            use soma_events::event_registry::SinkKind;
            use soma_events::events::Events;
            use soma_events::payload::notification::Notification;
            use soma_server::event_dispatch::{self, SinkExecutor};
            use soma_server::server_borrow::ServerBorrow;
            use soma_ui::pane::prompt::PanePromptSpec;

            use crate::prompt::command_prompt::set_pane_prompt;
            use crate::test_fixtures::mock;

            fn closed(server: ServerBorrow<'_>, _: &Notification) {
                let globals = server
                    .mux()
                    .globals();
                // User options are strings only, so each closed notice appends one mark.
                globals
                    .global_session_options()
                    .borrow_mut()
                    .set_string(b"@closed", b"x", true);
            }
            static SINKS: SinkExecutor = SinkExecutor::new(
                event_dispatch::control,
                closed,
                event_dispatch::hook_monitor,
                event_dispatch::wait_for,
            );

            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let owner = Rc::new(CommandFixture::with_tables(&mock::EXECUTOR, &SINKS));
            let core = owner.shared_state();
            let mut driver = command_test_support::IoFixture::start(owner).unwrap();
            let (_, pane, client) = attached_target(&core);
            let events = Events::new(
                core.events_borrow()
                    .dispatch(),
            );
            let sink = events.add_sink(b"pane-prompt-closed", SinkKind::HookEvent);
            for key in [Key::from_char('\r'), Key::from_char('\u{1b}')] {
                let options = core
                    .mux_borrow()
                    .globals()
                    .global_session_options();
                options
                    .borrow_mut()
                    .set_string(b"@closed", b"", false);
                set_pane_prompt(
                    core.command_borrow(),
                    pane,
                    Some(client),
                    PanePromptSpec::default(),
                    confirmation(&core, client, 0, b"set-option -g @accepted yes"),
                    None,
                );
                let event = KeyEvent {
                    key,
                    ..Default::default()
                };
                assert_eq!(server_client_handle_key(core.command_borrow(), client, event, None), None);
                assert_eq!(
                    core.ui_borrow()
                        .with_pane_ui(pane, |ui| ui.has_prompt()),
                    Some(false)
                );
                assert_eq!(
                    core.options(OptionOwner::GlobalSession)
                        .string(b"@closed"),
                    "x"
                );
                assert_eq!(
                    cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()),
                    u32::from(key == Key::from_char('\r')),
                    "only accepted empty input may enqueue the confirmation"
                );
                pane_prompt::clear_prompt(core.server_borrow(), pane);
                assert_eq!(
                    core.options(OptionOwner::GlobalSession)
                        .string(b"@closed"),
                    "x",
                    "an already cleared prompt publishes nothing"
                );
            }
            events.remove_sink(sink);
        }

        /// Checks immediate pane routing and the later queue position after a synchronous window switch.
        fn assert_prompt_window_switch(handled: bool) {
            use soma_command::command_borrow::CommandBorrow;
            use soma_command::queue::cmd_ctx::CmdCtx;
            use soma_command::queue::executor::{CmdResult, Executor};
            use soma_command::queue::queues::CommandQueues;
            use soma_kernel::queue_item::QueueItemId;
            use soma_language::command::Command;
            use soma_language::command_id::CommandId;
            use soma_queue::prepared_command::PreparedCommand;
            use soma_queue::queue_state::{self, QueueState};
            use soma_ui::pane::prompt::PanePromptSpec;
            use soma_ui::prompt::continuation::{CommandPromptEntry, CommandPromptState};
            use soma_ui::prompt::prompt::PromptResult;
            use soma_ui::prompt::prompt_flags::PromptFlags;
            use soma_ui::prompt::prompt_input::PromptFire;
            use soma_ui::prompt::prompt_kind::PromptKind;
            use soma_ui::status::prompt_spec::StatusPromptSpec;

            use crate::prompt::command_prompt::{set_pane_prompt, set_status_prompt};
            use crate::test_fixtures::{catalogue_command, mock, queue_trace, record_trace, tracing_command};

            fn tail(id: CommandId, command: &Command, context: &mut CmdCtx<'_, '_>) -> CmdResult {
                if id != CommandId::WaitFor
                    || !matches!(
                        command
                            .args()
                            .string(0),
                        Some(label) if label == b"handled" || label == b"unhandled"
                    )
                {
                    return mock::command(id, command, context);
                }
                let pane = context
                    .state()
                    .current_target()
                    .pane
                    .unwrap();
                let handled = command
                    .args()
                    .string(0)
                    .unwrap()
                    == b"handled";
                let mux = context
                    .command_borrow()
                    .mux();
                let pending = mux
                    .with_pane_process(pane, |record| {
                        let endpoint = record
                            .io()
                            .endpoint()
                            .unwrap();
                        endpoint.pending_write_bytes()
                    })
                    .unwrap();
                assert_eq!(pending, usize::from(!handled), "inserted key did not precede the tail");
                record_trace(context.state(), "tail");
                Ok(QueueFlow::Normal)
            }
            fn switch(
                command: CommandBorrow<'_>,
                client: Option<ClientKey>,
                fire: &mut PromptFire,
            ) -> PromptResult {
                let PromptContinuation::CommandPrompt(state) = &mut fire.continuation else {
                    panic!("old window received the key");
                };
                let pane = state.pane();
                let origin = state
                    .state_mut()
                    .origin_mut();
                let trace = CommandQueues::new(command)
                    .item(
                        origin
                            .item
                            .unwrap(),
                    )
                    .state();
                if pane.is_some() {
                    assert!(client.is_some());
                    record_trace(&trace, "pane");
                } else {
                    command
                        .mux()
                        .with_registry_mut(|models| {
                            models
                                .session_mut(
                                    origin
                                        .target
                                        .session
                                        .unwrap(),
                                )
                                .unwrap()
                                .set_current_key(
                                    origin
                                        .target
                                        .winlink,
                                );
                        });
                    record_trace(&trace, "status");
                }
                PromptResult::PROMPT_CLOSE
            }
            fn switching_prompt(
                target: ResolvedTarget,
                pane: Option<PaneKey>,
                anchor: QueueItemId,
            ) -> PromptContinuation {
                let mut prepared = PreparedCommand::default();
                prepared
                    .origin_mut()
                    .target = target;
                prepared
                    .origin_mut()
                    .item = Some(anchor);
                PromptContinuation::CommandPrompt(CommandPromptState::new(
                    Box::new(prepared),
                    PromptFlags::empty(),
                    PromptKind::PROMPT_TYPE_COMMAND,
                    pane,
                    vec![CommandPromptEntry {
                        input: None,
                        prompt: BString::from("switch"),
                    }],
                    0,
                    Vec::new(),
                ))
            }
            static EXECUTOR: Executor = Executor::new(tail, mock::continuation, mock::file_event, switch);

            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let owner = Rc::new(CommandFixture::with_executor(&EXECUTOR));
            let core = owner.shared_state();
            let mux = core.mux_borrow();
            let mut driver = command_test_support::IoFixture::start(owner).unwrap();
            let (_, old_pane, client) = attached_target(&core);
            let (session, old_link) = mux.with_registry(|models| {
                let session = models
                    .first_session_key()
                    .unwrap();
                (
                    session,
                    models
                        .session(session)
                        .unwrap()
                        .current_key()
                        .unwrap(),
                )
            });
            let window = window_lifecycle::create_window(core.server_borrow(), 20, 5, 0, 0);
            let pane = pane_create::add_pane(core.server_borrow(), window, None, 0, Default::default());
            layout_fix::init(core.server_borrow(), window, pane);
            mux.with_registry_mut(|models| {
                models
                    .window_mut(window)
                    .unwrap()
                    .set_active(Some(pane))
            });
            let link = session_links::attach(core.server_borrow(), session, window, 1).unwrap();
            let _sink = application_sink(&core, pane);
            let trace = Rc::new(QueueState::new(
                Some(ResolvedTarget {
                    pane: Some(pane),
                    ..ResolvedTarget::EMPTY
                }),
                None,
                queue_state::QueueStateFlags::empty(),
            ));
            let anchor = core
                .client_borrow()
                .admission()
                .append(Some(client), tracing_command(core.client_borrow(), Rc::clone(&trace), "anchor"));
            set_pane_prompt(
                core.command_borrow(),
                old_pane,
                Some(client),
                PanePromptSpec {
                    flags: PromptFlags::KEY,
                    ..Default::default()
                },
                confirmation(&core, client, b'y', b"set-option -g @wrong-window yes"),
                None,
            );
            set_pane_prompt(
                core.command_borrow(),
                pane,
                Some(client),
                PanePromptSpec {
                    input: b"2",
                    flags: if handled {
                        PromptFlags::KEY
                    } else {
                        PromptFlags::NUMERIC
                    },
                    ..Default::default()
                },
                switching_prompt(
                    ResolvedTarget {
                        pane: Some(pane),
                        ..ResolvedTarget::EMPTY
                    },
                    Some(pane),
                    anchor,
                ),
                None,
            );
            set_status_prompt(
                core.command_borrow(),
                client,
                StatusPromptSpec {
                    target: None,
                    message: None,
                    input: Some(b"1"),
                    flags: PromptFlags::NUMERIC,
                    kind: PromptKind::PROMPT_TYPE_COMMAND,
                },
                switching_prompt(
                    ResolvedTarget {
                        session: Some(session),
                        winlink: Some(link),
                        ..ResolvedTarget::EMPTY
                    },
                    None,
                    anchor,
                ),
                None,
            );
            core.client_borrow()
                .admission()
                .append(
                    Some(client),
                    catalogue_command(
                        core.client_borrow(),
                        &[b"wait-for", if handled { b"handled" } else { b"unhandled" }],
                        Some(Rc::clone(&trace)),
                    ),
                );
            let event = KeyEvent {
                key: Key::from_char('x') | KeyModifiers::SENT,
                ..Default::default()
            };

            let inserted = server_client_handle_key(core.command_borrow(), client, event.clone(), Some(anchor));
            assert_eq!(inserted.is_some(), !handled);
            assert_eq!(queue_trace(&trace), ["status", "pane"]);
            if !handled {
                assert!(server_client_handle_key(core.command_borrow(), client, event, None).is_some());
            }
            assert_eq!(
                cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()),
                if handled { 2 } else { 4 }
            );
            assert_eq!(queue_trace(&trace), ["status", "pane", "anchor", "tail"]);
            assert_eq!(
                mux.with_pane_process(pane, |record| record
                    .io()
                    .endpoint()
                    .unwrap()
                    .pending_write_bytes()),
                Some(if handled { 0 } else { 2 })
            );
            mux.with_registry_mut(|models| {
                models
                    .session_mut(session)
                    .unwrap()
                    .set_current_key(Some(old_link))
            });
            pane_prompt::clear_prompt(core.server_borrow(), old_pane);
        }

        /// C server-client.c:1712–1728: the callback's new window supplies the pane prompt before any enqueue.
        #[test]
        fn prompt_window_switch_retargets_a_handling_pane_prompt_without_enqueueing() {
            assert_prompt_window_switch(true);
        }

        /// C server-client.c:1712–1750: an unhandled key uses the new pane, inserts after its anchor or appends last.
        #[test]
        fn prompt_window_switch_retargets_before_inserting_or_appending() {
            assert_prompt_window_switch(false);
        }

        /// C server-client.c:1354–1368: invalid mouse geometry still updates client and session activity first.
        #[test]
        fn rejected_mouse_geometry_updates_both_activity_owners() {
            use soma_runtime::runtime_startup;

            use crate::test_fixtures as command_test_support;
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let owner = command_test_support::test_core();
            let core = owner.shared_state();
            let mut driver = command_test_support::IoFixture::start(owner).unwrap();
            let (_, _, client) = attached_target(&core);
            let session = ClientView::new(core.client_borrow(), client)
                .read(Client::session_key)
                .unwrap();
            let previous = Timestamp::new(123, 456_000).unwrap();
            ClientView::new(core.client_borrow(), client).update(|client| client.record_key_activity(previous));
            Sessions::new(core.mux_borrow()).update_activity(session, Some(previous));
            let event = KeyEvent {
                key: Key::MOUSE,
                m: MouseEvent {
                    x: 100,
                    y: 100,
                    button: 3,
                    ..Default::default()
                },
                ..Default::default()
            };
            server_client_handle_key(core.command_borrow(), client, event, None).unwrap();

            assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 1);

            let activity = ClientView::new(core.client_borrow(), client).read(Client::activity_time);
            assert!(activity > previous);
            assert_eq!(
                core.mux_borrow()
                    .with_registry(|models| models
                        .session(session)
                        .unwrap()
                        .activity_time()),
                activity
            );
            assert!(!ClientView::new(core.client_borrow(), client).read(|client| {
                client
                    .tty()
                    .is_dragging()
            }));
        }

        /// Installs a floating pane with known content so drag effects and later damage have distinct observations.
        pub(super) fn floating_target(core: &CommandFixture, window: WindowKey) -> PaneKey {
            use soma_emulator::input::parser::input_parser::InputOwner;
            use soma_emulator::input::parser::input_parser_handle::InputParserHandle;
            use soma_mux::window::layout_types::LayoutGeometry;
            use soma_server::pane_input;

            let pane =
                pane_create::add_pane(core.server_borrow(), window, None, 0, spawn::flags::SpawnFlags::FLOATING);
            let cell = core
                .mux_borrow()
                .with_registry_mut(|models| {
                    let window = models
                        .window_mut(window)
                        .unwrap();
                    let cell = layout_tree::layout_floating_pane(
                        window,
                        None,
                        LayoutGeometry {
                            sx: 5,
                            sy: 1,
                            xoff: 5,
                            yoff: 2,
                        },
                    );
                    window.move_pane_in_z_order(pane, 0);
                    cell
                });
            layout_fix::assign_pane(core.server_borrow(), window, cell, pane, false);
            layout_fix::fix_panes(core.server_borrow(), window, None);
            let parser = core
                .server_borrow()
                .with_input(None, |input| InputParserHandle::new(input, InputOwner::Pane(pane)));
            core.mux_borrow()
                .with_registry_and_screens_mut(|_, screens| {
                    screens
                        .get_mut(pane)
                        .unwrap()
                        .install_input_parser(parser);
                });
            pane_input::parse_buffer(core.server_borrow(), pane, b"FLOAT");
            pane
        }

        /// C server-client.c:1377–1380: SyncStart precedes drag output and remains open through damage redraw.
        #[test]
        fn drag_update_starts_sync_before_movement_and_damage_redraw() {
            use soma_runtime::runtime_startup;
            use soma_ui::redraw::screen_redraw::ScreenRedraw;

            use crate::test_fixtures as command_test_support;
            use crate::test_fixtures::root::client_tty;
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let owner = command_test_support::test_core();
            let core = owner.shared_state();
            let mux = core.mux_borrow();
            let clients = core.client_borrow();
            let (window, _, client) = {
                let _entered = runtime.enter();
                attached_target(&core)
            };
            let floating = floating_target(&core, window);
            let pane_id = mux.with_registry(|models| {
                models
                    .pane(floating)
                    .unwrap()
                    .id()
                    .get()
            });
            let view = ClientView::new(clients, client);
            view.update(|client| {
                let tty = client.tty_mut();
                tty.note_drag(
                    mouse_button::LEFT,
                    Point {
                        x: 5,
                        y: 2,
                    },
                );
                tty.set_last_mouse_pane(pane_id);
                tty.set_drag_update(Some(DragAction::JoinMove));
            });
            clients
                .output()
                .send(client, TtyOutputCommand::SyncEnd);
            let _ = client_tty::tty_bytes(&core, client);
            let mut driver = {
                let _entered = runtime.enter();
                command_test_support::IoFixture::start(owner).unwrap()
            };
            let event = KeyEvent {
                key: Key::MOUSE,
                m: MouseEvent {
                    x: 8,
                    y: 2,
                    last_x: 6,
                    last_y: 2,
                    button: mouse_button::DRAG,
                    last_button: mouse_button::LEFT,
                    ..Default::default()
                },
                ..Default::default()
            };
            {
                let _entered = runtime.enter();
                server_client_handle_key(core.command_borrow(), client, event, None).unwrap();
                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 1);
            }
            assert_eq!(
                mux.with_registry(|models| models
                    .pane(floating)
                    .unwrap()
                    .position()),
                Point {
                    x: 7,
                    y: 2
                }
            );
            assert!(!mux.with_registry(|models| {
                models
                    .window(window)
                    .unwrap()
                    .damage()
                    .is_empty()
            }));
            let direct = client_tty::tty_bytes(&core, client);
            assert!(direct.starts_with(b"S1;"), "sync did not precede drag output: {direct:?}");
            assert!(
                !direct
                    .windows(3)
                    .any(|bytes| bytes == b"S2;")
            );

            ScreenRedraw::new(core.ui_borrow()).damage(client);
            let damage = client_tty::tty_bytes(&core, client);
            assert!(
                damage
                    .windows(5)
                    .any(|bytes| bytes == b"FLOAT"),
                "drag did not reach damage rendering: {damage:?}"
            );
            assert!(
                !damage
                    .windows(3)
                    .any(|bytes| bytes == b"S1;" || bytes == b"S2;")
            );
            clients
                .output()
                .send(client, TtyOutputCommand::SyncEnd);
            assert_eq!(client_tty::tty_bytes(&core, client), b"S2;");
        }

        /// C server-client.c:1049–1064: wheels retain drag handlers; release runs with live drag data before end.
        #[test]
        fn wheel_keeps_the_drag_until_release_uses_its_origin_then_ends_it() {
            use soma_runtime::runtime_startup;

            use crate::test_fixtures as command_test_support;
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let core = command_test_support::test_core();
            let mux = core.mux_borrow();
            let (window, _, client) = attached_target(&core);
            let pane = floating_target(&core, window);
            let pane_id = mux.with_registry(|models| {
                models
                    .pane(pane)
                    .unwrap()
                    .id()
                    .get()
            });
            let view = ClientView::new(core.client_borrow(), client);
            view.update(|client| {
                let tty = client.tty_mut();
                tty.note_drag(
                    mouse_button::LEFT,
                    Point {
                        x: 5,
                        y: 2,
                    },
                );
                tty.set_last_mouse_pane(pane_id);
                tty.set_drag_update(Some(DragAction::CopyUpdate));
                tty.set_drag_release(Some(DragAction::SplitResize));
            });
            for button in [mouse_button::WHEEL_UP, mouse_button::WHEEL_DOWN] {
                let mut event = KeyEvent {
                    key: Key::MOUSE,
                    m: MouseEvent {
                        x: 6,
                        y: 2,
                        button,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                assert_ne!(server_client_check_mouse(core.command_borrow(), client, &mut event), Key::UNKNOWN);
                view.read(|client| {
                    assert!(
                        client
                            .tty()
                            .is_dragging()
                    );
                    assert_eq!(
                        client
                            .tty()
                            .drag_release(),
                        Some(DragAction::SplitResize)
                    );
                    assert_eq!(
                        client
                            .tty()
                            .last_mouse_pane(),
                        Some(pane_id)
                    );
                });
            }
            let old_size = mux.with_registry(|models| {
                models
                    .pane(pane)
                    .unwrap()
                    .size()
            });
            let mut release = KeyEvent {
                key: Key::MOUSE,
                m: MouseEvent {
                    x: 10,
                    y: 3,
                    button: 3,
                    last_button: mouse_button::LEFT,
                    ..Default::default()
                },
                ..Default::default()
            };

            let key = server_client_check_mouse(core.command_borrow(), client, &mut release);

            assert!(key.is_type(KeyType::MouseDragEnd));
            assert_ne!(
                mux.with_registry(|models| models
                    .pane(pane)
                    .unwrap()
                    .size()),
                old_size,
                "release lost its live target/origin"
            );
            view.read(|client| {
                let tty = client.tty();
                assert!(!tty.is_dragging());
                assert_eq!((tty.drag_update(), tty.drag_release(), tty.last_mouse_pane()), (None, None, None));
            });
        }
    }

    mod status_drags {
        use soma_config::options::option_def::OptionDef;
        use soma_kernel::mouse::MouseEvent;
        use soma_server::{session_links, terminal_viewport};
        use soma_ui::redraw::screen_redraw::ScreenRedraw;
        use soma_ui::status::status_line::StatusLine;

        use super::*;
        use crate::test_fixtures::root;

        pub(super) fn status_target(
            core: &CommandFixture,
            lines: u32,
            top: bool,
        ) -> (WindowKey, PaneKey, ClientKey) {
            let mux = core.mux_borrow();
            let (window, left, _) = root::split_window(core, 60, 20 - lines);
            let session = test_fixtures::session(core, b"mouse");
            let link = session_links::attach(core.server_borrow(), session, window, 0).unwrap();
            mux.with_registry_mut(|registry| {
                let session = registry
                    .session_mut(session)
                    .unwrap();
                session.set_current_key(Some(link));
                session.set_status_geometry(lines, i32::from(!top));
            });
            let client = test_fixtures::register_test_client_with_flags_and_session(
                core,
                b"mouse",
                ClientFlags::TERMINAL,
                Some(session),
            );
            let mut status = StatusLine::default();
            status.init(core.ui_borrow(), 60);
            core.ui_borrow()
                .with_client_and_view_mut(client, |client, view| {
                    client.reset_status_entries();
                    *view.status_line_mut() = status;
                })
                .unwrap();
            ClientView::new(core.client_borrow(), client).update(|client| {
                client
                    .tty_mut()
                    .set_size(
                        Size {
                            width: 60,
                            height: 20,
                        },
                        Size::default(),
                    );
            });
            install_terminal(core, client);
            terminal_viewport::update_client(core.server_borrow(), client);
            let options = mux
                .globals()
                .global_session_options();
            for name in [b"status-style".as_slice(), b"status-fg", b"status-bg", b"status-format"] {
                options
                    .borrow_mut()
                    .set_default(OptionDef::find(name).unwrap(), None);
            }
            (window, left, client)
        }

        fn set_status_format(core: &CommandFixture, client: ClientKey, format: &[u8]) {
            let options = core
                .mux_borrow()
                .globals()
                .global_session_options();
            let mut options = options.borrow_mut();
            let entry = options
                .get_only_mut(b"status-format")
                .unwrap();
            entry
                .array_set(b"0", format, false)
                .unwrap();
            drop(options);
            ClientView::new(core.client_borrow(), client)
                .update(|client| client.request_redraw_of(ClientFlags::REDRAW_STATUS));
            ScreenRedraw::new(core.ui_borrow()).screen(client);
        }

        fn status_hit(core: &CommandFixture, client: ClientKey, format: &[u8], expected: Key) -> MouseEvent {
            set_status_format(core, client, format);
            let session = ClientView::new(core.client_borrow(), client)
                .read(Client::session_key)
                .unwrap();
            let selected = core
                .mux_borrow()
                .with_registry(|models| {
                    models
                        .session(session)
                        .unwrap()
                        .current_key()
                });
            let mut event = mouse_event(2, 19, mouse_button::WHEEL_UP);
            assert_eq!(server_client_check_mouse(core.command_borrow(), client, &mut event), expected);
            assert_eq!(
                (
                    event
                        .m
                        .status_at,
                    event
                        .m
                        .status_lines
                ),
                (Some(19), 1)
            );
            assert!(
                !event
                    .m
                    .ignore
            );
            assert_eq!(ClientView::new(core.client_borrow(), client).read(Client::session_key), Some(session));
            assert_eq!(
                core.mux_borrow()
                    .with_registry(|models| models
                        .session(session)
                        .unwrap()
                        .current_key()),
                selected
            );
            event.m
        }

        #[test]
        fn no_status_range_uses_the_default_location() {
            use crate::test_fixtures as command_test_support;
            let core = command_test_support::test_core();
            let (_, _, client) = status_target(&core, 1, false);
            let session = ClientView::new(core.client_borrow(), client)
                .read(Client::session_key)
                .unwrap();
            let mouse = status_hit(&core, client, b"#[norange]PLAIN", Key::WHEELUP_STATUS_DEFAULT);
            assert_mouse_target(&core, &mouse, session, None, None);
        }

        #[test]
        fn left_status_range_keeps_its_location() {
            use crate::test_fixtures as command_test_support;
            let core = command_test_support::test_core();
            let (_, _, client) = status_target(&core, 1, false);
            let session = ClientView::new(core.client_borrow(), client)
                .read(Client::session_key)
                .unwrap();
            let mouse = status_hit(&core, client, b"#[range=left]LEFT#[norange]", Key::WHEELUP_STATUS_LEFT);
            assert_mouse_target(&core, &mouse, session, None, None);
        }

        #[test]
        fn right_status_range_keeps_its_location() {
            use crate::test_fixtures as command_test_support;
            let core = command_test_support::test_core();
            let (_, _, client) = status_target(&core, 1, false);
            let session = ClientView::new(core.client_borrow(), client)
                .read(Client::session_key)
                .unwrap();
            let mouse = status_hit(&core, client, b"#[range=right]RIGHT#[norange]", Key::WHEELUP_STATUS_RIGHT);
            assert_mouse_target(&core, &mouse, session, None, None);
        }

        #[test]
        fn pane_status_range_targets_its_pane_without_selecting_it() {
            use crate::test_fixtures as command_test_support;
            let core = command_test_support::test_core();
            let (window, left, client) = status_target(&core, 1, false);
            let (right, id) = core
                .mux_borrow()
                .with_registry(|models| {
                    let right = models
                        .window(window)
                        .unwrap()
                        .pane_keys()
                        .find(|key| *key != left)
                        .unwrap();
                    (
                        right,
                        models
                            .pane(right)
                            .unwrap()
                            .id(),
                    )
                });
            let session = ClientView::new(core.client_borrow(), client)
                .read(Client::session_key)
                .unwrap();
            let format = format!("#[range=pane|%{id}]PANE#[norange]");
            let mouse = status_hit(&core, client, format.as_bytes(), Key::WHEELUP_STATUS);
            assert_mouse_target(&core, &mouse, session, None, Some(right));
            assert_eq!(
                core.mux_borrow()
                    .with_registry(|models| models
                        .window(window)
                        .unwrap()
                        .active_key()),
                Some(left)
            );
        }

        #[test]
        fn window_status_range_uses_the_attached_sessions_link_index() {
            use soma_server::session_links;

            use crate::test_fixtures as command_test_support;
            let core = command_test_support::test_core();
            let (_, _, client) = status_target(&core, 1, false);
            let session = ClientView::new(core.client_borrow(), client)
                .read(Client::session_key)
                .unwrap();
            let other = command_test_support::window(core.server_borrow(), Size::default());
            let other_session = test_fixtures::session(&core, b"other");
            session_links::attach(core.server_borrow(), other_session, other, 7).unwrap();
            let target = command_test_support::window(core.server_borrow(), Size::default());
            let link = session_links::attach(core.server_borrow(), session, target, 7).unwrap();
            let mouse = status_hit(&core, client, b"#[range=window|7]WINDOW#[norange]", Key::WHEELUP_STATUS);
            assert_mouse_target(&core, &mouse, session, Some(target), None);
            // Dispatch marks a classified event valid before resolving a command's mouse target.
            let mut classified = mouse;
            classified.valid = true;
            let resolved = core
                .mux_borrow()
                .with_registry(|models| {
                    models
                        .targets()
                        .mouse_window(&classified)
                });
            assert_eq!(resolved, (Some(session), Some(link)));
        }

        #[test]
        fn session_status_range_targets_another_session_without_switching() {
            use crate::test_fixtures as command_test_support;
            let core = command_test_support::test_core();
            let (_, _, client) = status_target(&core, 1, false);
            let target = test_fixtures::session(&core, b"other");
            let id = core
                .mux_borrow()
                .with_registry(|models| {
                    models
                        .session(target)
                        .unwrap()
                        .id()
                });
            let format = format!("#[range=session|{id}]SESSION#[norange]");
            let mouse = status_hit(&core, client, format.as_bytes(), Key::WHEELUP_STATUS);
            assert_mouse_target(&core, &mouse, target, None, None);
        }

        #[test]
        fn user_status_range_uses_status_without_a_model_target() {
            use crate::test_fixtures as command_test_support;
            let core = command_test_support::test_core();
            let (_, _, client) = status_target(&core, 1, false);
            let session = ClientView::new(core.client_borrow(), client)
                .read(Client::session_key)
                .unwrap();
            let mouse = status_hit(&core, client, b"#[range=user|custom]USER#[norange]", Key::WHEELUP_STATUS);
            assert_mouse_target(&core, &mouse, session, None, None);
        }

        #[test]
        fn control_status_range_adds_its_index_to_control_zero() {
            use crate::test_fixtures as command_test_support;
            let core = command_test_support::test_core();
            let (_, _, client) = status_target(&core, 1, false);
            let session = ClientView::new(core.client_borrow(), client)
                .read(Client::session_key)
                .unwrap();
            let expected = Key::from(
                (KeyType::WheelUp as u64) << 32
                    | (MouseLocation::Control0 as u64 + 7) << KEYC_MOUSE_LOCATION_SHIFT,
            );
            let mouse = status_hit(&core, client, b"#[range=control|7]CONTROL#[norange]", expected);
            assert_mouse_target(&core, &mouse, session, None, None);
        }

        #[test]
        fn status_drags_never_acquire_a_pane_and_a_new_pane_drag_still_does() {
            use crate::test_fixtures as command_test_support;
            for lines in 1..=3 {
                for top in [false, true] {
                    let core = command_test_support::test_core();
                    let mux = core.mux_borrow();
                    let (_, left, client) = status_target(&core, lines, top);
                    let view = ClientView::new(core.client_borrow(), client);
                    let pane_id = mux.with_registry(|registry| {
                        registry
                            .pane(left)
                            .unwrap()
                            .id()
                            .get()
                    });
                    for (format, location) in [
                        (BString::from("plain"), MouseLocation::StatusDefault),
                        (
                            BString::from("#[range=window|0]WINDOW WINDOW WINDOW#[norange]"),
                            MouseLocation::Status,
                        ),
                        (
                            BString::from(format!("#[range=pane|%{pane_id}]PANE PANE PANE PANE#[norange]")),
                            MouseLocation::Status,
                        ),
                        (
                            BString::from("#[range=control|0]CONTROL CONTROL CONTROL#[norange]"),
                            MouseLocation::Control0,
                        ),
                    ] {
                        view.update(|client| {
                            client
                                .tty_mut()
                                .end_drag()
                        });
                        set_status_format(&core, client, &format);
                        let status_y = if top { 0 } else { 20 - lines };
                        let mut event = KeyEvent {
                            key: Key::MOUSE,
                            m: MouseEvent {
                                x: 11,
                                y: status_y,
                                last_x: 10,
                                last_y: status_y,
                                button: mouse_button::DRAG | mouse_button::CTRL,
                                last_button: mouse_button::CTRL,
                                ..MouseEvent::default()
                            },
                            ..KeyEvent::default()
                        };
                        let expected = Key::from(
                            (KeyType::MouseDrag as u64) << 32
                                | 1 << KEYC_MOUSE_BUTTON_SHIFT
                                | (location as u64) << KEYC_MOUSE_LOCATION_SHIFT,
                        ) | KeyModifiers::CTRL;
                        assert_eq!(
                            server_client_check_mouse(core.command_borrow(), client, &mut event),
                            expected
                        );
                        assert_eq!(
                            view.read(|client| client
                                .tty()
                                .drag_origin()),
                            Point {
                                x: 10,
                                y: status_y
                            }
                        );
                        assert!(view.read(|client| {
                            client
                                .tty()
                                .drag_started_on_status()
                        }));
                        assert_eq!(
                            view.read(|client| client
                                .tty()
                                .last_mouse_pane()),
                            None
                        );
                        event
                            .m
                            .last_x = event
                            .m
                            .x;
                        event
                            .m
                            .last_y = event
                            .m
                            .y;
                        event
                            .m
                            .x = 16;
                        event
                            .m
                            .y = 8;
                        assert_eq!(
                            server_client_check_mouse(core.command_borrow(), client, &mut event),
                            expected,
                            "status drag became a pane binding: lines={lines} top={top}"
                        );
                        assert_eq!(
                            view.read(|client| client
                                .tty()
                                .last_mouse_pane()),
                            None
                        );
                    }
                    view.update(|client| {
                        client
                            .tty_mut()
                            .end_drag()
                    });
                    let mut pane_drag = KeyEvent {
                        key: Key::MOUSE,
                        m: MouseEvent {
                            x: 10,
                            y: 8,
                            last_x: 5,
                            last_y: 6,
                            button: mouse_button::DRAG,
                            last_button: mouse_button::LEFT,
                            ..MouseEvent::default()
                        },
                        ..KeyEvent::default()
                    };
                    let key = server_client_check_mouse(core.command_borrow(), client, &mut pane_drag);
                    assert_eq!(
                        key,
                        Key::from(
                            (KeyType::MouseDrag as u64) << 32
                                | 1 << KEYC_MOUSE_BUTTON_SHIFT
                                | (MouseLocation::Pane as u64) << KEYC_MOUSE_LOCATION_SHIFT,
                        )
                    );
                    assert!(!view.read(|client| {
                        client
                            .tty()
                            .drag_started_on_status()
                    }));
                    assert_eq!(
                        view.read(|client| client
                            .tty()
                            .last_mouse_pane()),
                        Some(pane_id)
                    );
                    assert_eq!(
                        view.read(|client| client
                            .tty()
                            .drag_origin()),
                        Point {
                            x: 5,
                            y: if top { 6 - lines } else { 6 }
                        }
                    );
                }
            }
        }
    }

    mod admission {
        use super::*;

        /// Given an ignoring message, theme reports update even a read-only client without dismissing it.
        #[test]
        fn theme_reports_precede_message_and_read_only_admission() {
            use soma_runtime::runtime_startup;
            use soma_ui::status::status_line;

            use crate::test_fixtures as command_test_support;
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            for flags in [ClientFlags::empty(), ClientFlags::READ_ONLY] {
                let core = command_test_support::test_core();
                let (_, _, client) = dispatch_witnesses::attached_target(&core);
                ClientView::new(core.client_borrow(), client).update(|client| {
                    client.apply_flags(flags, ClientFlags::empty());
                });
                status_line::status_message_set(
                    core.ui_borrow(),
                    Some(client),
                    Some(-1),
                    false,
                    true,
                    false,
                    |message| message.bytes(b"keep"),
                );
                for (key, theme) in [
                    (Key::REPORT_LIGHT_THEME, ClientTheme::THEME_LIGHT),
                    (Key::REPORT_DARK_THEME, ClientTheme::THEME_DARK),
                ] {
                    // When
                    let event = KeyEvent {
                        key,
                        ..Default::default()
                    };
                    let queued = server_client_handle_key(core.command_borrow(), client, event, None);

                    // Then
                    assert_eq!(queued, None);
                    assert_eq!(ClientView::new(core.client_borrow(), client).read(Client::theme), theme);
                    core.ui_borrow()
                        .with_client_view(client, |view| {
                            assert_eq!(view.message_string(), Some(BStr::new(b"keep")));
                        })
                        .unwrap();
                }
            }
        }

        /// Given a registered client without a session, when a key arrives, then it is not queued.
        #[test]
        fn a_client_without_a_session_does_not_queue_keys() {
            use crate::test_fixtures as command_test_support;
            use crate::test_fixtures::root::control;
            // Given
            let core = command_test_support::test_core();
            let client = control::queued_client(&core);
            let event = KeyEvent {
                key: Key::from_char('x'),
                ..KeyEvent::default()
            };

            // When / Then
            assert_eq!(server_client_handle_key(core.command_borrow(), client, event, None), None);
        }

        /// Given an unattached client with a live session, when a key arrives, then it is not queued.
        #[test]
        fn an_unattached_client_does_not_queue_keys() {
            use crate::test_fixtures as command_test_support;
            // Given
            let core = command_test_support::test_core();
            let session = test_fixtures::session(&core, b"keys");
            let client = test_fixtures::register_test_client_with_flags_and_session(
                &core,
                b"keys",
                ClientFlags::UNATTACHED,
                Some(session),
            );
            let event = KeyEvent {
                key: Key::from_char('x'),
                ..KeyEvent::default()
            };

            // When / Then
            assert_eq!(server_client_handle_key(core.command_borrow(), client, event, None), None);
        }

        /// Given a client whose session was removed, when a key arrives, then the stale key is rejected.
        #[test]
        fn a_stale_session_does_not_queue_keys() {
            use crate::test_fixtures as command_test_support;
            // Given
            let core = command_test_support::test_core();
            let session = test_fixtures::session(&core, b"keys");
            let client = test_fixtures::register_test_client_with_session(&core, b"keys", session);
            assert!(
                Sessions::new(core.mux_borrow())
                    .take_reclaimable_session(session)
                    .is_some()
            );
            let event = KeyEvent {
                key: Key::from_char('x'),
                ..KeyEvent::default()
            };

            // When / Then
            assert_eq!(server_client_handle_key(core.command_borrow(), client, event, None), None);
        }

        /// Given an attached client with an ignoring message, when a key arrives, then the message survives.
        #[test]
        fn an_ignoring_message_consumes_the_key_without_clearing() {
            use soma_ui::status::status_line;

            use crate::test_fixtures as command_test_support;
            // Given
            let core = command_test_support::test_core();
            command_test_support::initialize_options(core.mux_borrow());
            let session = test_fixtures::session(&core, b"keys");
            let client = test_fixtures::register_test_client_with_session(&core, b"keys", session);
            status_line::status_message_set(
                core.ui_borrow(),
                Some(client),
                Some(-1),
                false,
                true,
                false,
                |message| message.bytes(b"keep"),
            );
            let event = KeyEvent {
                key: Key::from_char('x'),
                ..KeyEvent::default()
            };

            // When
            let queued = server_client_handle_key(core.command_borrow(), client, event, None);

            // Then
            assert_eq!(queued, None);
            core.ui_borrow()
                .with_client_view(client, |client| {
                    assert_eq!(
                        client
                            .message_string()
                            .unwrap(),
                        BStr::new(b"keep")
                    );
                })
                .unwrap();
        }
    }

    mod queueing {
        use soma_command::queue::queues::cmdq_next;

        use super::*;

        /// Given read-only clients, when keys append or insert after another client's item, then queue ownership stays intact.
        #[test]
        fn read_only_keys_preserve_messages_and_the_insertion_queue() {
            use soma_ui::status::status_line;
            use tokio::runtime;

            use crate::test_fixtures as command_test_support;
            // Given
            let runtime = runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let owner = command_test_support::test_core();
            let core = owner.shared_state();
            command_test_support::initialize_options(core.mux_borrow());
            let mut driver = command_test_support::IoFixture::start(owner).unwrap();
            let session = test_fixtures::session(&core, b"keys");
            let first = test_fixtures::register_test_client_with_flags_and_session(
                &core,
                b"first",
                ClientFlags::READ_ONLY,
                Some(session),
            );
            let second = test_fixtures::register_test_client_with_flags_and_session(
                &core,
                b"second",
                ClientFlags::READ_ONLY,
                Some(session),
            );
            for key in [first, second] {
                status_line::status_message_set(
                    core.ui_borrow(),
                    Some(key),
                    Some(-1),
                    false,
                    true,
                    false,
                    |message| message.bytes(b"keep"),
                );
            }
            let event = KeyEvent {
                key: Key::from_char('x'),
                ..KeyEvent::default()
            };

            // When
            let after = server_client_handle_key(core.command_borrow(), first, event.clone(), None).unwrap();
            let inserted = server_client_handle_key(core.command_borrow(), second, event, Some(after)).unwrap();

            // Then
            assert_ne!(inserted, after, "insertion returned the preceding item");
            assert_eq!(
                CommandQueues::new(core.command_borrow())
                    .item(after)
                    .client_key(),
                Some(first)
            );
            assert_eq!(
                CommandQueues::new(core.command_borrow())
                    .item(inserted)
                    .client_key(),
                Some(first)
            );
            for key in [first, second] {
                core.ui_borrow()
                    .with_client_view(key, |client| {
                        assert_eq!(
                            client
                                .message_string()
                                .unwrap(),
                            BStr::new(b"keep")
                        );
                    })
                    .unwrap();
            }
            // A queued key may outlive attachment; drain through the real callback before dropping its queue.
            core.client_borrow()
                .with_clients_mut(|clients| {
                    for key in [first, second] {
                        clients
                            .client_mut(key)
                            .unwrap()
                            .set_session(None);
                    }
                });
            assert_eq!(cmdq_next(core.command_borrow(), Some(first), &mut driver.io_context()), 2);
        }
    }

    mod binding_dispatch {
        use std::rc::Rc;

        use super::super::*;
        use crate::test_fixtures::test_core;

        #[test]
        fn read_only_dispatch_rejects_without_retaining_the_list() {
            use soma_command::{parser, queue};
            use soma_test_harness::local_runtime;

            use crate::test_fixtures as command_test_support;
            use crate::test_fixtures::root::clients::register_test_client_with_flags;

            let core = test_core();
            // Draining the rejected items reports to the message log, which reads `message-limit`.
            command_test_support::initialize_options(core.mux_borrow());
            let client = register_test_client_with_flags(&core, b"read-only", ClientFlags::READ_ONLY);
            let clients = core.client_borrow();
            let key = Key::from_char('x');
            for (text, retained) in
                [(b"kill-server".as_slice(), 0), (b"switch-client", 1), (b"switch-client ; kill-server", 0)]
            {
                let list = parser::entry::parse(core.command_borrow(), text, None).unwrap();
                let weak = Rc::downgrade(&list);
                clients
                    .bindings()
                    .add(
                        core.format_borrow()
                            .characters(),
                        b"read-only",
                        key,
                        None,
                        false,
                        Some(list),
                    );
                let table = KeyTableRef::lookup(clients.bindings(), b"read-only", false).unwrap();
                let binding = table
                    .table()
                    .binding_cloned(key)
                    .unwrap();
                assert_eq!(weak.strong_count(), 2);
                let item =
                    key_bindings_dispatch(core.command_borrow(), &binding, None, Some(client), None, None);
                assert_eq!(
                    CommandQueues::new(core.command_borrow())
                        .item(item)
                        .command()
                        .is_some(),
                    retained != 0
                );
                assert_eq!(weak.strong_count(), 2 + retained);
                drop(binding);
                clients
                    .bindings()
                    .remove_binding(
                        core.format_borrow()
                            .characters(),
                        b"read-only",
                        key,
                    );
                assert_eq!(weak.strong_count(), retained);
            }
            local_runtime::run_local(|| async move {
                let root = core.shared_state();
                let mut driver = command_test_support::IoFixture::start(core).unwrap();
                queue::queues::cmdq_next(root.command_borrow(), Some(client), &mut driver.io_context());
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    mod key_dispatch {

        /// Given an installed menu, when keys keep, redraw or select it, then only dismissal reports close.
        #[test]
        fn navigation_keeps_the_menu_and_selection_submits_the_command_once() {
            use soma_command::queue::queues::cmdq_next;
            use soma_config::options::option_owner::OptionOwner;
            use soma_kernel::border::BoxLines;
            use soma_kernel::geometry::Point;
            use soma_kernel::key::key::Key;
            use soma_kernel::key_event::KeyEvent;
            use soma_runtime::runtime_startup;
            use soma_server::window_menu::{close_menu, display_menu};
            use soma_ui::overlay::menu::{
                self, Menu, MenuDisplayOptions, MenuFlags, MenuItemSpec, MenuKeyInput, MenuKeyOutcome,
            };

            use crate::key_dispatch::settle_menu_key;
            use crate::test_fixtures::IoFixture;
            use crate::test_fixtures::root::PaneFixture;

            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let core = fixture.core();
            let mut driver = IoFixture::start(core.shared_state()).unwrap();
            let (client, window) = core
                .client_borrow()
                .with_registry_and_clients(|models, clients| {
                    let client = clients.client_keys()[0];
                    let window = clients
                        .client_current_window(models, client)
                        .unwrap();
                    (
                        client,
                        window
                            .key()
                            .unwrap(),
                    )
                });
            let mut choices = Menu::new(
                core.mux_borrow()
                    .widths(),
                b"",
            );
            for (name, command) in [
                (b"one".as_slice(), b"set-option -ag @selected wrong".as_slice()),
                (b"", b""),
                (b"-disabled", b""),
                (b"four", b"set-option -ag @selected four"),
            ] {
                choices.add_item(
                    core.ui_borrow(),
                    MenuItemSpec {
                        name,
                        key: Key::NONE,
                        command: Some(command),
                    },
                    None,
                    client,
                    None,
                );
            }
            let options = core
                .mux_borrow()
                .globals()
                .global_session_options();
            options
                .borrow_mut()
                .set_string(b"@selected", b"", false);
            let installed = display_menu(
                core.server_borrow(),
                choices,
                client,
                MenuDisplayOptions {
                    flags: MenuFlags::NO_MOUSE,
                    starting_choice: 0,
                    event: None,
                    position: Point::default(),
                    lines: BoxLines::BOX_LINES_SINGLE,
                    styles: [None; 3],
                    target: None,
                    callback: None,
                },
            );
            assert_eq!(installed, Some(()));
            // When / Then
            for (key, close) in [(Key::from_char('x'), false), (Key::DOWN, false), (Key::from_char('\r'), true)]
            {
                let event = KeyEvent {
                    key,
                    ..KeyEvent::default()
                };
                let outcome = menu::menu_key(
                    core.ui_borrow(),
                    window,
                    MenuKeyInput {
                        key: event.key,
                        mouse: &event.m,
                    },
                );
                assert_eq!(
                    core.options(OptionOwner::GlobalSession)
                        .string(b"@selected"),
                    b"",
                    "UI must return the command without executing it"
                );
                assert_eq!(matches!(outcome, MenuKeyOutcome::Submit(_)), close);
                if let MenuKeyOutcome::Submit(submission) = &outcome {
                    assert_eq!(submission.command, b"set-option -ag @selected four");
                }
                settle_menu_key(core.command_borrow(), client, window, outcome);
                assert_eq!(
                    cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()),
                    u32::from(close)
                );
            }
            assert_eq!(
                core.options(OptionOwner::GlobalSession)
                    .string(b"@selected"),
                b"four"
            );
            close_menu(core.server_borrow(), window);
            let event = KeyEvent::default();
            assert!(matches!(
                menu::menu_key(
                    core.ui_borrow(),
                    window,
                    MenuKeyInput {
                        key: event.key,
                        mouse: &event.m
                    }
                ),
                MenuKeyOutcome::Close
            ));
            assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 0);
            assert_eq!(
                core.options(OptionOwner::GlobalSession)
                    .string(b"@selected"),
                b"four",
                "closing again must not repeat the selected command"
            );
        }
    }
}
