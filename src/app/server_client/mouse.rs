use super::*;
use crate::geometry::{Point, Rect, Size};
use crate::mux::model::PaneKey;
use crate::ui::status_view::StatusView;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MouseClassification {
    event_type: KeyType,
    position: Point,
    button: u32,
    ignore: bool,
}

pub(super) enum DragCallback {
    Update,
    Release,
}

pub(super) fn dispatch_mouse_drag(core: &CoreState, key: ClientKey, mouse: &mut MouseEvent, kind: DragCallback) {
    let dispatch = core.with_registry_mut(|registry| {
        let client = registry
            .client_mut(key)
            .expect("drag client disappeared");
        let callback = match kind {
            DragCallback::Update => Some(
                client
                    .tty
                    .mouse_drag_update
                    .expect("drag update callback missing"),
            ),
            DragCallback::Release => {
                client
                    .tty
                    .mouse_drag_release
            }
        };
        callback
    });
    if let Some(callback) = dispatch {
        // Drag effects may look up the client again, so release the registry first.
        callback(core, key, mouse);
    }
}

fn classify_mouse_event(core: &CoreState, client: &mut Client, event: &KeyEvent) -> Option<MouseClassification> {
    let mouse = &event.m;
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
    if event.key == Key::DOUBLECLICK {
        classification.event_type = KeyType::DoubleClick;
        classification.ignore = true;
        crate::log_debug!("double-click at {},{}", position.x, position.y);
    } else if mouse.sgr_type != ' ' as u32
        && mouse.sgr_button & MOUSE_MASK_DRAG != 0
        && mouse.sgr_button & MOUSE_MASK_BUTTONS == 3
        || mouse.sgr_type == ' ' as u32
            && mouse.button & MOUSE_MASK_DRAG != 0
            && mouse.button & MOUSE_MASK_BUTTONS == 3
            && mouse.last_button & MOUSE_MASK_BUTTONS == 3
    {
        classification.event_type = KeyType::MouseMove;
        classification.button = 0;
        crate::log_debug!("move at {},{}", position.x, position.y);
    } else if mouse.button & MOUSE_MASK_DRAG != 0 {
        classification.event_type = KeyType::MouseDrag;
        if client
            .tty
            .mouse_drag_flag
            != 0
        {
            if mouse.x == mouse.last_x && mouse.y == mouse.last_y {
                return None;
            }
            crate::log_debug!("drag update at {},{}", position.x, position.y);
        } else {
            classification.position = Point {
                x: mouse.last_x,
                y: mouse.last_y,
            };
            classification.button = mouse.last_button;
            crate::log_debug!("drag start at {},{}", mouse.last_x, mouse.last_y);
        }
    } else if mouse.button & MOUSE_MASK_BUTTONS == MOUSE_WHEEL_UP
        || mouse.button & MOUSE_MASK_BUTTONS == MOUSE_WHEEL_DOWN
    {
        classification.event_type = if mouse.button & MOUSE_MASK_BUTTONS == MOUSE_WHEEL_UP {
            KeyType::WheelUp
        } else {
            KeyType::WheelDown
        };
        crate::log_debug!("wheel at {},{}", position.x, position.y);
    } else if mouse.button & MOUSE_MASK_BUTTONS == 3 {
        classification.event_type = KeyType::MouseUp;
        classification.button = if mouse.sgr_type == 'm' as u32 {
            mouse.sgr_button
        } else {
            mouse.last_button
        };
        crate::log_debug!("up at {},{}", position.x, position.y);
    } else {
        let owner = DeadlineOwner::Client(
            client
                .registry_identity()
                .1,
        );
        if client
            .flags
            .contains(ClientFlags::DOUBLE_CLICK)
        {
            core.disarm(owner, DeadlineKind::ClientClick);
            client
                .flags
                .remove(ClientFlags::DOUBLE_CLICK);
            client
                .flags
                .insert(ClientFlags::TRIPLE_CLICK);
            classification.event_type = KeyType::SecondClick;
            crate::log_debug!("second-click at {},{}", position.x, position.y);
        } else if client
            .flags
            .contains(ClientFlags::TRIPLE_CLICK)
        {
            core.disarm(owner, DeadlineKind::ClientClick);
            client
                .flags
                .remove(ClientFlags::TRIPLE_CLICK);
            classification.event_type = KeyType::TripleClick;
            crate::log_debug!("triple-click at {},{}", position.x, position.y);
        } else {
            client
                .flags
                .insert(ClientFlags::DOUBLE_CLICK);
            crate::log_debug!("down at {},{}", position.x, position.y);
        }
    }
    Some(classification)
}

pub(super) fn server_client_check_mouse(core: &CoreState, client_key: ClientKey, event: &mut KeyEvent) -> Key {
    let client_view = ClientView::new(core, client_key);
    let (session_key, session_id, session_owner, window_key, window_id, last_pane_key) =
        core.with_registry(|registry| {
            let client = registry
                .client(client_key)
                .expect("mouse client disappeared");
            let session_key = client
                .session_key()
                .expect("mouse client has no session");
            let session = registry
                .session(session_key)
                .expect("mouse session disappeared");
            let window = registry
                .client_current_window(client_key)
                .expect("mouse window disappeared");
            let window_key = window
                .key
                .expect("mouse window has no key");
            let mouse = &event.m;
            crate::log_debug!(
                "{} mouse {:02x} at {},{} (last {},{}) ({})",
                LogBytes(client.name()),
                mouse.button,
                mouse.x,
                mouse.y,
                mouse.last_x,
                mouse.last_y,
                client
                    .tty
                    .mouse_drag_flag,
            );
            let last_pane_id = client
                .tty
                .mouse_last_pane;
            let last_pane_key = if last_pane_id == -1 {
                None
            } else {
                registry.pane_key_by_id(PaneId::new(last_pane_id as u32))
            };
            if last_pane_key.is_some() {
                crate::log_debug!("{} mouse last pane %{}", LogBytes(client.name()), last_pane_id as u32);
            }
            (
                session_key,
                session
                    .id
                    .get(),
                session.option_owner(),
                window_key,
                window
                    .id
                    .get(),
                last_pane_key,
            )
        });
    let mut pane_key = None;
    let mut px: u32 = 0;
    let mut py: u32 = 0;
    let mut sl_mpos = 0;
    let mut modal_drag = false;
    let deadline_owner = DeadlineOwner::Client(client_key);
    let mut loc: MouseLocation = MouseLocation::Nowhere;
    let Some(classification) = client_view.update(|client| classify_mouse_event(core, client, event)) else {
        return Key::UNKNOWN;
    };
    let mut event_type = classification.event_type;
    let Point {
        x,
        y,
    } = classification.position;
    let button = classification.button;
    let mouse = &mut event.m;
    mouse.session_id = session_id as i32;
    mouse.window_id = -1;
    mouse.pane_id = -1;
    mouse.ignore = classification.ignore;
    let status = StatusView::new(core);
    mouse.status_at = status.at_line(client_key);
    mouse.status_lines = status.line_size(client_key);
    if mouse.status_at != -1
        && y >= mouse.status_at as u32
        // A terminal reply can make the status start wrap past the tty height.
        && y < (mouse.status_at as u32).wrapping_add(mouse.status_lines)
    {
        let range = client_view.read(|client| status_get_range(client, x, y - mouse.status_at as u32));
        match range {
            None => loc = MouseLocation::StatusDefault,
            Some(range) => match range.range_type {
                RangeType::None => {
                    return Key::UNKNOWN;
                }
                RangeType::Left => {
                    crate::log_debug!("mouse range: left");
                    loc = MouseLocation::StatusLeft;
                }
                RangeType::Right => {
                    crate::log_debug!("mouse range: right");
                    loc = MouseLocation::StatusRight;
                }
                RangeType::Pane => {
                    let found_pane = core
                        .with_registry(|registry| registry.pane_key_by_id(PaneId::new(range.range_argument)));
                    if found_pane.is_none() {
                        return Key::UNKNOWN;
                    }
                    mouse.pane_id = range.range_argument as i32;
                    crate::log_debug!("mouse range: pane %{}", mouse.pane_id);
                    loc = MouseLocation::Status;
                }
                RangeType::Window => {
                    let window_id = core.with_registry(|registry| {
                        let session = registry
                            .session(session_key)
                            .expect("mouse session is live");
                        let winlink =
                            registry.winlink(session.winlink_at_index(range.range_argument as i32)?)?;
                        let window = registry
                            .window(
                                winlink
                                    .window_key()
                                    .expect("mouse winlink window key"),
                            )
                            .expect("mouse window is live");
                        Some(
                            window
                                .id
                                .get() as i32,
                        )
                    });
                    let Some(window_id) = window_id else {
                        return Key::UNKNOWN;
                    };
                    mouse.window_id = window_id;
                    crate::log_debug!("mouse range: window @{}", mouse.window_id);
                    loc = MouseLocation::Status;
                }
                RangeType::Session => {
                    if core
                        .sessions()
                        .find_by_id(SessionId::new(range.range_argument))
                        .is_none()
                    {
                        return Key::UNKNOWN;
                    }
                    mouse.session_id = range.range_argument as i32;
                    crate::log_debug!("mouse range: session ${}", mouse.session_id);
                    loc = MouseLocation::Status;
                }
                RangeType::User => {
                    crate::log_debug!("mouse range: user");
                    loc = MouseLocation::Status;
                }
                RangeType::Control => {
                    let control = range.range_argument;
                    crate::log_debug!("mouse range: control {control}");
                    loc = MouseLocation::try_from((MouseLocation::Control0 as u32) + control)
                        .expect("control ranges are 0-9");
                }
            },
        }
    }
    if loc == MouseLocation::Nowhere
        && client_view.read(|client| {
            client
                .tty
                .mouse_scrolling
        })
    {
        if let Some(last_pane) = last_pane_key {
            loc = MouseLocation::ScrollbarSlider;
            let (pane_id, window_id) = mouse_pane_ids(core, last_pane);
            mouse.pane_id = pane_id as i32;
            mouse.window_id = window_id as i32;
        }
    } else if loc == MouseLocation::Nowhere {
        px = x;
        if mouse.status_at == 0 && y >= mouse.status_lines {
            py = y - mouse.status_lines;
        } else if mouse.status_at > 0 && y >= mouse.status_at as u32 {
            py = (mouse.status_at - 1) as u32;
        } else {
            py = y;
        }
        let Rect {
            origin,
            size,
        } = client_view.read(|client| {
            client
                .tty
                .viewport()
                .area
        });
        (mouse.offset_x, mouse.offset_y) = (origin.x, origin.y);
        crate::log_debug!(
            "mouse window @{} at {},{} ({}x{})",
            window_id,
            mouse.offset_x,
            mouse.offset_y,
            size.width,
            size.height,
        );
        if px > size.width || py > size.height {
            server_client_update_scrollbar_hover(core, client_key, event_type, -1, -1);
            return Key::UNKNOWN;
        }
        // Terminal mouse coordinates can reach u32::MAX before viewport translation.
        px = px.wrapping_add(mouse.offset_x);
        py = py.wrapping_add(mouse.offset_y);
        let modal_key = core.with_registry(|registry| {
            registry
                .window_storage(window_key)
                .expect("mouse window disappeared")
                .modal_key()
        });
        if let Some(modal_pane) = modal_key
            && !window_pane_contains(
                core,
                modal_pane,
                Point {
                    x: px,
                    y: py,
                },
            )
        {
            if last_pane_key == Some(modal_pane)
                && client_view.read(|client| {
                    client
                        .tty
                        .mouse_drag_flag
                        != 0
                })
                && (event_type == KeyType::MouseDrag || event_type == KeyType::MouseUp)
            {
                modal_drag = true;
                pane_key = Some(modal_pane);
                loc = MouseLocation::Pane;
                let (pane_id, window_id) = mouse_pane_ids(core, modal_pane);
                mouse.pane_id = pane_id as i32;
                mouse.window_id = window_id as i32;
            } else {
                server_client_update_scrollbar_hover(core, client_key, event_type, -1, -1);
                // Closing the modal pane must observe a committed, ended drag.
                client_view.update(end_mouse_drag);
                let close_on_click = core.with_registry(|registry| {
                    registry
                        .pane(modal_pane)
                        .expect("modal mouse pane disappeared")
                        .flags
                        .contains(PaneFlags::CLOSEONCLICK)
                });
                if close_on_click
                    && (event_type == KeyType::MouseDown
                        || event_type == KeyType::SecondClick
                        || event_type == KeyType::TripleClick)
                {
                    crate::app::server_actions::ServerActions::new(core).kill_pane(modal_pane);
                }
                return Key::UNKNOWN;
            }
        }
        server_client_update_scrollbar_hover(core, client_key, event_type, px as i32, py as i32);
        if !modal_drag {
            if event_type == KeyType::MouseDrag && last_pane_key.is_some() {
                pane_key = last_pane_key;
            } else {
                pane_key = core
                    .windows()
                    .pane_at(window_key, px, py);
            }
        }
        if let Some(pane) = pane_key {
            if !modal_drag {
                (loc, sl_mpos) = server_client_check_mouse_in_pane(core, pane, px as i32, py as i32);
            }
            let (pane_id, window_id) = mouse_pane_ids(core, pane);
            if loc == MouseLocation::Pane {
                crate::log_debug!("mouse {x},{y} on pane %{pane_id}");
            } else if loc == MouseLocation::Border {
                if let Some(range) = window_pane_status_get_range(core, Some(pane), px, py) {
                    loc = MouseLocation::try_from((MouseLocation::Control0 as u32) + range.range_argument)
                        .expect("control ranges are 0-9");
                }
                crate::log_debug!("mouse on pane %{pane_id} border");
            } else if loc == MouseLocation::ScrollbarUp
                || loc == MouseLocation::ScrollbarSlider
                || loc == MouseLocation::ScrollbarDown
            {
                crate::log_debug!("mouse on pane %{pane_id} scrollbar");
            }
            mouse.pane_id = pane_id as i32;
            mouse.window_id = window_id as i32;
        } else {
            loc = MouseLocation::Empty;
            mouse.window_id = window_id as i32;
            crate::log_debug!("mouse {x},{y} on empty area");
        }
    } else {
        server_client_update_scrollbar_hover(core, client_key, event_type, -1, -1);
    }
    let event_pane = match u32::try_from(mouse.pane_id) {
        Ok(pane_id) => Some(PaneId::new(pane_id)),
        Err(_) => None,
    };
    if event_type == KeyType::MouseDown
        || event_type == KeyType::SecondClick
        || event_type == KeyType::TripleClick
    {
        let click_order = client_view.update(|client| {
            if event_type != KeyType::MouseDown
                && (mouse.button != client.click_button
                    || Some(loc) != client.click_location
                    || event_pane != client.click_pane)
            {
                event_type = KeyType::MouseDown;
                crate::log_debug!("click sequence reset at {x},{y}");
                client
                    .flags
                    .remove(ClientFlags::TRIPLE_CLICK);
                client
                    .flags
                    .insert(ClientFlags::DOUBLE_CLICK);
            }
            if event_type == KeyType::TripleClick || KEYC_CLICK_TIMEOUT == 0 {
                return None;
            }
            client.click_event = *mouse;
            client.click_button = mouse.button;
            client.click_location = Some(loc);
            client.click_pane = event_pane;
            Some(
                client
                    .click_deadline_order
                    .expect("client missing click deadline order"),
            )
        });
        if let Some(click_order) = click_order {
            crate::log_debug!("click timer started");
            core.try_arm(
                deadline_owner,
                DeadlineKind::ClientClick,
                click_order,
                Instant::now() + Duration::from_millis(KEYC_CLICK_TIMEOUT),
            )
            .unwrap_or_else(|_| crate::fatalx!("client click deadline registration failed"));
        }
    }
    let mut key = Key::UNKNOWN;
    if event_type != KeyType::MouseDrag
        && event_type != KeyType::WheelUp
        && event_type != KeyType::WheelDown
        && event_type != KeyType::DoubleClick
        && event_type != KeyType::TripleClick
        && client_view.read(|client| {
            client
                .tty
                .mouse_drag_flag
                != 0
        })
    {
        // The release callback sees the live drag, and may re-enter the registry.
        dispatch_mouse_drag(core, client_key, mouse, DragCallback::Release);
        client_view.update(end_mouse_drag);
        event_type = KeyType::MouseDragEnd;
    }
    if event_type == KeyType::MouseMove && loc == MouseLocation::Pane {
        key = Key::MOUSEMOVE_PANE;
        let active_key = core.with_registry(|registry| {
            registry
                .window_storage(window_key)
                .expect("mouse window disappeared")
                .active_key()
        });
        if let Some(pane) = pane_key
            && Some(pane) != active_key
            && option_number(core, session_owner, b"focus-follows-mouse") != 0
        {
            window_redraw_active_switch(core, window_key, pane);
            window_set_active_pane(core, window_key, pane, true);
            crate::app::server_actions::ServerActions::new(core).redraw_window_borders(window_key);
            crate::app::server_actions::ServerActions::new(core).status_window(window_key);
        }
    }
    if event_type == KeyType::MouseDrag {
        client_view.update(|client| {
            let tty = &mut client.tty;
            if tty
                .mouse_drag_update
                .is_some()
            {
                key = Key::DRAGGING;
            }
            if tty.mouse_drag_flag == 0 {
                tty.mouse_drag_x = px;
                tty.mouse_drag_y = py;
            }
            tty.mouse_drag_flag = (button & MOUSE_MASK_BUTTONS) as i32 + 1;
        });
        if last_pane_key.is_none()
            && let Some(pane) = core
                .windows()
                .pane_at(window_key, px, py)
        {
            let pane_id = core.with_registry(|registry| {
                registry
                    .pane(pane)
                    .expect("mouse pane disappeared")
                    .id
                    .get()
            });
            client_view.update(|client| {
                client
                    .tty
                    .mouse_last_pane = pane_id as i32
            });
        }
        if loc == MouseLocation::ScrollbarSlider {
            client_view.update(|client| {
                let tty = &mut client.tty;
                if !tty.mouse_scrolling {
                    tty.mouse_scrolling = true;
                    tty.mouse_slider_mpos = if mouse.status_at == 0 {
                        (sl_mpos + mouse.status_lines) as i32
                    } else {
                        sl_mpos as i32
                    };
                }
            });
        }
    }
    if key == Key::UNKNOWN {
        let button_number: u32 = match button & MOUSE_MASK_BUTTONS {
            MOUSE_BUTTON_1 => 1,
            MOUSE_BUTTON_2 => 2,
            MOUSE_BUTTON_3 => 3,
            MOUSE_BUTTON_6 => 6,
            MOUSE_BUTTON_7 => 7,
            MOUSE_BUTTON_8 => 8,
            MOUSE_BUTTON_9 => 9,
            MOUSE_BUTTON_10 => 10,
            MOUSE_BUTTON_11 => 11,
            _ => 0,
        };
        key = Key::from(
            (event_type as u64) << 32
                | (button_number as u64) << KEYC_MOUSE_BUTTON_SHIFT
                | (loc as u64) << KEYC_MOUSE_LOCATION_SHIFT,
        );
    }
    if button & MOUSE_MASK_META != 0 {
        key |= KeyModifiers::META;
    }
    if button & MOUSE_MASK_CTRL != 0 {
        key |= KeyModifiers::CTRL;
    }
    if button & MOUSE_MASK_SHIFT != 0 {
        key |= KeyModifiers::SHIFT;
    }
    if log_get_level() != 0 {
        crate::log_debug!("mouse key is {}", LogBytes(&key.name(core.utf8(), true)));
    }
    key
}

fn end_mouse_drag(client: &mut Client) {
    let tty = &mut client.tty;
    tty.mouse_drag_update = None;
    tty.mouse_drag_release = None;
    tty.mouse_drag_flag = 0;
    tty.mouse_scrolling = false;
    tty.mouse_slider_mpos = -1;
    tty.mouse_last_pane = -1;
}

// Mouse targets use public IDs while their window may already be retained only as storage.
fn mouse_pane_ids(core: &CoreState, key: PaneKey) -> (u32, u32) {
    core.with_registry(|registry| {
        let pane = registry
            .pane(key)
            .expect("mouse pane disappeared");
        let window = registry
            .window_storage(
                pane.window_key()
                    .expect("mouse pane has no window"),
            )
            .expect("mouse pane window disappeared");
        (
            pane.id
                .get(),
            window
                .id
                .get(),
        )
    })
}

pub(super) fn server_client_update_scrollbar_hover(
    core: &CoreState,
    client: ClientKey,
    event_type: KeyType,
    mouse_x: i32,
    mouse_y: i32,
) {
    if event_type != KeyType::MouseMove {
        return;
    }
    let panes = core.with_registry(|registry| {
        let window = registry.client_current_window(client)?;
        registry.window_pane_keys(
            window
                .key
                .expect("mouse window missing key"),
        )
    });
    let Some(panes) = panes else { return };
    for pane_key in panes {
        let hovered = core.with_registry(|registry| {
            let pane = registry.pane(pane_key)?;
            let window = registry.window_storage(pane.window_key()?)?;
            if !pane.is_visible(window) {
                return None;
            }
            let width = pane
                .scrollbar_style
                .scrollbar_width() as u32;
            let pad = pane
                .scrollbar_style
                .scrollbar_pad() as u32;
            let mut total = width + pad;
            if total == 0 || total > pane.sx {
                total = pane.sx;
            }
            let (start, end) = if window.sb_pos == PANE_SCROLLBARS_LEFT {
                (pane.xoff, pane.xoff + total as i32 - 1)
            } else {
                let end = pane.xoff + pane.sx as i32 - 1;
                (end - total as i32 + 1, end)
            };
            Some(
                pane.scrollbar_overlay(window, registry)
                    && mouse_y >= pane.yoff
                    && mouse_y < pane.yoff + pane.sy as i32
                    && mouse_x >= start
                    && mouse_x <= end,
            )
        });
        let Some(hovered) = hovered else { continue };
        core.with_registry_mut(|registry| {
            registry
                .pane_mut(pane_key)
                .expect("hover pane disappeared")
                .sb_auto_hover = i32::from(hovered);
        });
        if hovered {
            window_pane_scrollbar_show(core, pane_key, true);
        } else {
            window_pane_scrollbar_start_timer(core, pane_key);
        }
    }
}

pub(super) fn server_client_check_mouse_in_pane(
    core: &CoreState,
    pane: PaneKey,
    mouse_x: i32,
    mouse_y: i32,
) -> (MouseLocation, u32) {
    // Option queries borrow the registry themselves, before the geometry snapshot.
    let pane_status = window_pane_get_pane_status(core, pane);
    let pane_lines = core
        .panes()
        .pane_border_lines(pane);
    let (window_key, area, slider_top, slider_bottom, pane_floating, sb_pos, scrollbar_overlay, scrollbar) =
        core.with_registry(|registry| {
            let pane = registry
                .pane(pane)
                .expect("mouse pane disappeared");
            let window_key = pane
                .window_key()
                .expect("mouse pane has no window");
            let window = registry
                .window_storage(window_key)
                .expect("mouse window disappeared");
            let scrollbar_overlay = pane.scrollbar_overlay(window, registry);
            let scrollbar = if pane.scrollbar_visible(window, registry) {
                let width = pane
                    .scrollbar_style
                    .scrollbar_width();
                let width = if scrollbar_overlay {
                    width.min(pane.sx as i32)
                } else {
                    width
                };
                (
                    width,
                    pane.scrollbar_style
                        .scrollbar_pad(),
                )
            } else {
                (0, 0)
            };
            let area = Rect {
                origin: Point {
                    x: pane.xoff,
                    y: pane.yoff,
                },
                size: Size {
                    width: pane.sx,
                    height: pane.sy,
                },
            };
            let slider_top = pane.yoff + pane.sb_slider_y as i32;
            (
                window_key,
                area,
                slider_top,
                slider_top + pane.sb_slider_h as i32 - 1,
                pane.is_floating(&window.layout),
                window.sb_pos,
                scrollbar_overlay,
                scrollbar,
            )
        });
    let Point {
        x: xoff,
        y: yoff,
    } = area.origin;
    let Size {
        width,
        height,
    } = area.size;
    let (mut scrollbar_width, mut scrollbar_pad) = scrollbar;
    let pane_status_line = if pane_status == PANE_STATUS_TOP {
        yoff - 1
    } else if pane_status == PANE_STATUS_BOTTOM {
        yoff + height as i32
    } else {
        -1
    };
    let mut border_left = xoff - 1;
    if !scrollbar_overlay && sb_pos == PANE_SCROLLBARS_LEFT {
        border_left -= scrollbar_pad + scrollbar_width;
    }
    if scrollbar_overlay
        && scrollbar_width != 0
        && mouse_y >= yoff
        && mouse_y < yoff + height as i32
        && mouse_x >= xoff
        && mouse_x < xoff + width as i32
    {
        let (scrollbar_start, scrollbar_end) = if sb_pos == PANE_SCROLLBARS_LEFT {
            let start = xoff;
            (start, start + scrollbar_width - 1)
        } else {
            let end = xoff + width as i32 - 1;
            (end - scrollbar_width + 1, end)
        };
        if mouse_x >= scrollbar_start && mouse_x <= scrollbar_end {
            if mouse_y < slider_top {
                return (MouseLocation::ScrollbarUp, 0);
            } else if mouse_y <= slider_bottom {
                return (MouseLocation::ScrollbarSlider, (mouse_y - slider_top) as u32);
            } else {
                return (MouseLocation::ScrollbarDown, 0);
            }
        }
        return (MouseLocation::Pane, 0);
    }
    if (pane_status != PANE_STATUS_OFF && mouse_y != pane_status_line && mouse_y != yoff + height as i32
        || yoff == 0 && mouse_y < height as i32
        || mouse_y >= yoff && mouse_y < yoff + height as i32)
        && (sb_pos == PANE_SCROLLBARS_RIGHT && mouse_x < xoff + width as i32 + scrollbar_pad + scrollbar_width
            || sb_pos == PANE_SCROLLBARS_LEFT && mouse_x < xoff + width as i32 - scrollbar_pad - scrollbar_width)
    {
        if sb_pos == PANE_SCROLLBARS_RIGHT
            && mouse_x >= xoff + width as i32 + scrollbar_pad
            && mouse_x < xoff + width as i32 + scrollbar_pad + scrollbar_width
            || sb_pos == PANE_SCROLLBARS_LEFT
                && mouse_x >= xoff - scrollbar_pad - scrollbar_width
                && mouse_x < xoff - scrollbar_pad
        {
            if mouse_y < slider_top {
                return (MouseLocation::ScrollbarUp, 0);
            } else if mouse_y <= slider_bottom {
                return (MouseLocation::ScrollbarSlider, (mouse_y - slider_top) as u32);
            } else {
                return (MouseLocation::ScrollbarDown, 0);
            }
        } else if pane_floating
            && pane_lines != PaneBorderLines::PANE_LINES_NONE
            && (mouse_x == border_left || mouse_y == yoff - 1 || mouse_y == yoff + height as i32)
        {
            return (MouseLocation::Border, 0);
        } else {
            return (MouseLocation::Pane, 0);
        }
    }
    let borders: smallvec::SmallVec<[_; 8]> = core.with_registry(|registry| {
        let window = registry
            .window_storage(window_key)
            .expect("mouse window disappeared");
        window
            .pane_keys()
            .collect()
    });
    for key in borders {
        let border = core.with_registry(|registry| {
            let border_pane = registry.pane(key)?;
            let window = registry
                .window_storage(window_key)
                .expect("mouse window disappeared");
            if !border_pane.is_visible(window) {
                return None;
            }
            let scrollbar = if border_pane.reserves_scrollbar(window, registry) {
                (
                    border_pane
                        .scrollbar_style
                        .scrollbar_width(),
                    border_pane
                        .scrollbar_style
                        .scrollbar_pad(),
                )
            } else {
                (0, 0)
            };
            Some((
                border_pane.xoff,
                border_pane.yoff,
                border_pane.sx,
                border_pane.sy,
                border_pane.is_floating(&window.layout),
                scrollbar,
            ))
        });
        let Some((x, y, width, height, floating, scrollbar)) = border else {
            continue;
        };
        if floating
            && core
                .panes()
                .pane_border_lines(key)
                == PaneBorderLines::PANE_LINES_NONE
        {
            continue;
        }
        (scrollbar_width, scrollbar_pad) = scrollbar;
        let border_top = y - 1;
        let border_bottom = y + height as i32;
        border_left = x - 1;
        let border_right = if sb_pos == PANE_SCROLLBARS_LEFT {
            border_left -= scrollbar_pad + scrollbar_width;
            x + width as i32
        } else {
            x + width as i32 + scrollbar_pad + scrollbar_width
        };
        if mouse_y >= y - 1 && mouse_y <= border_bottom {
            if mouse_x == border_right {
                return (MouseLocation::Border, 0);
            }
            if pane_floating && mouse_x == border_left {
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

#[cfg(test)]
mod tests {
    use super::*;

    mod pane_hits {
        use super::*;
        use crate::config::options::OptionDef;

        /// Given a horizontal split, when hit-tested, then body, border and outside remain distinct.
        #[test]
        fn split_body_border_and_outside() {
            // Given
            let core = crate::app::core::test_core();
            let (_, left, _) = crate::mux::layout::test_support::split_window(&core, 81, 24);
            core.global_window_options()
                .borrow_mut()
                .set_default(&core, OptionDef::find(b"pane-border-lines").unwrap());

            // When / Then
            for (x, expected) in
                [(10, MouseLocation::Pane), (40, MouseLocation::Border), (60, MouseLocation::Nowhere)]
            {
                assert_eq!(server_client_check_mouse_in_pane(&core, left, x, 5), (expected, 0), "x={x}");
            }
        }
    }

    mod classification {
        use super::*;

        /// Given a timeout click, when classified, then its position is retained but pane input is ignored.
        #[test]
        fn timeout_double_click_is_not_forwarded() {
            // Given
            let core = crate::app::core::test_core();
            let mut client = Client::empty();
            let event = KeyEvent {
                key: Key::DOUBLECLICK,
                m: MouseEvent {
                    x: 12,
                    y: 7,
                    button: MOUSE_BUTTON_2 | MOUSE_MASK_CTRL,
                    ..MouseEvent::default()
                },
                ..KeyEvent::default()
            };

            // When
            let classified = classify_mouse_event(&core, &mut client, &event).expect("click was ignored");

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
            // Given
            let core = crate::app::core::test_core();
            let client_key = core.with_registry_mut(|registry| {
                registry
                    .try_insert_client(Box::new(Client::empty()))
                    .unwrap_or_else(|_| panic!("mouse client fixture"))
            });
            let event = KeyEvent {
                key: Key::MOUSE,
                m: MouseEvent {
                    button: MOUSE_BUTTON_1,
                    ..MouseEvent::default()
                },
                ..KeyEvent::default()
            };
            let view = ClientView::new(&core, client_key);
            view.update(|client| client.set_registry_identity(core.handle(), client_key));
            for (event_type, click_flags) in [
                (KeyType::MouseDown, ClientFlags::DOUBLE_CLICK),
                (KeyType::SecondClick, ClientFlags::TRIPLE_CLICK),
                (KeyType::TripleClick, ClientFlags::empty()),
                (KeyType::MouseDown, ClientFlags::DOUBLE_CLICK),
            ] {
                // When
                let classified = view
                    .update(|client| classify_mouse_event(&core, client, &event))
                    .unwrap();

                // Then
                assert_eq!(classified.event_type, event_type);
                assert_eq!(
                    view.read(|client| client.flags & (ClientFlags::DOUBLE_CLICK | ClientFlags::TRIPLE_CLICK)),
                    click_flags,
                    "click sequence flags changed"
                );
            }
        }

        /// Given wheel reports during a drag, when classified, then the wheel wins and the drag state survives.
        #[test]
        fn wheel_reports_preserve_the_active_drag() {
            // Given
            let core = crate::app::core::test_core();
            let mut client = Client::empty();
            client
                .tty
                .mouse_drag_flag = 2;
            for (button, event_type) in
                [(MOUSE_WHEEL_UP, KeyType::WheelUp), (MOUSE_WHEEL_DOWN, KeyType::WheelDown)]
            {
                let event = KeyEvent {
                    key: Key::MOUSE,
                    m: MouseEvent {
                        button: button | MOUSE_MASK_SHIFT,
                        ..MouseEvent::default()
                    },
                    ..KeyEvent::default()
                };

                // When
                let classified = classify_mouse_event(&core, &mut client, &event).expect("wheel was ignored");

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
                        .tty
                        .mouse_drag_flag,
                    2,
                    "wheel ended the drag"
                );
            }
        }

        /// Given a first drag report, when classified, then the previous position and button start the drag.
        #[test]
        fn drag_start_uses_the_previous_report() {
            // Given
            let core = crate::app::core::test_core();
            let mut client = Client::empty();
            let event = KeyEvent {
                key: Key::MOUSE,
                m: MouseEvent {
                    x: 12,
                    y: 7,
                    last_x: 10,
                    last_y: 5,
                    button: MOUSE_MASK_DRAG | MOUSE_BUTTON_1,
                    last_button: MOUSE_BUTTON_2,
                    ..MouseEvent::default()
                },
                ..KeyEvent::default()
            };

            // When
            let classified = classify_mouse_event(&core, &mut client, &event).expect("drag was ignored");

            // Then
            assert_eq!(classified.event_type, KeyType::MouseDrag);
            assert_eq!(
                classified.position,
                Point {
                    x: 10,
                    y: 5
                }
            );
            assert_eq!(classified.button, MOUSE_BUTTON_2);
        }

        /// Given an active drag without movement, when classified, then no duplicate update is dispatched.
        #[test]
        fn stationary_drag_has_no_event() {
            // Given
            let core = crate::app::core::test_core();
            let mut client = Client::empty();
            client
                .tty
                .mouse_drag_flag = 1;
            let event = KeyEvent {
                key: Key::MOUSE,
                m: MouseEvent {
                    x: 10,
                    y: 5,
                    last_x: 10,
                    last_y: 5,
                    button: MOUSE_MASK_DRAG | MOUSE_BUTTON_1,
                    ..MouseEvent::default()
                },
                ..KeyEvent::default()
            };

            // When / Then
            assert_eq!(classify_mouse_event(&core, &mut client, &event), None);
        }

        /// Given an SGR release, when classified, then its button overrides the previous report's button.
        #[test]
        fn sgr_release_preserves_its_button_and_modifiers() {
            // Given
            let core = crate::app::core::test_core();
            let mut client = Client::empty();
            let event = KeyEvent {
                key: Key::MOUSE,
                m: MouseEvent {
                    button: 3,
                    last_button: MOUSE_BUTTON_1,
                    sgr_type: 'm' as u32,
                    sgr_button: MOUSE_BUTTON_2 | MOUSE_MASK_CTRL,
                    ..MouseEvent::default()
                },
                ..KeyEvent::default()
            };

            // When
            let classified = classify_mouse_event(&core, &mut client, &event).expect("release was ignored");

            // Then
            assert_eq!(classified.event_type, KeyType::MouseUp);
            assert_eq!(classified.button, MOUSE_BUTTON_2 | MOUSE_MASK_CTRL);
        }
    }
}
