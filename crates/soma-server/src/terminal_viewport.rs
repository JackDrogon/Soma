use soma_deadline::deadline_kind::DeadlineKind;
use soma_deadline::deadline_owner::DeadlineOwner;
use soma_deadline::deadline_state::DueDeadline;
use soma_emulator::screen::screen::ScreenMode;
use soma_kernel::client_flags::ClientFlags;
use soma_kernel::geometry::{Point, Size};
use soma_kernel::model_key::{ClientKey, PaneKey, SessionKey, WindowKey};
use soma_platform::log::log_bytes::LogBytes;
use soma_tty::client_tty::tty_viewport::{TtyViewport, ViewportInput};

use super::server_borrow::ServerBorrow;

/// Recomputes and commits a terminal client's viewport without holding client borrows across sampling.
/// Ports `tty_update_client_offset()`; only changed rectangles request window/status redraws.
pub fn update_client(server: ServerBorrow<'_>, key: ClientKey) {
    // Step 1: sample at the original status/window/visible-screen boundary.
    let Some(input) = sample_input(server, key) else { return };

    // Step 2: compute without borrowing client, model or screen storage.
    let (view, (pan_window, pan)) = TtyViewport::compute(input);

    // Step 3: commit client pan, terminal geometry and conditional redraw together.
    server
        .clients()
        .with_clients_mut(|clients| {
            let Some(client) = clients.client_mut(key) else { return };
            client.set_pan_window_key(pan_window);
            client.set_pan(pan);
            let Some((old, new)) = view.apply(client.tty_mut()) else {
                return;
            };
            let (old_origin, old_size) = (old.origin, old.size);
            let (origin, size) = (new.origin, new.size);
            soma_platform::log_debug!(
                "tty_update_client_offset: {} offset has changed ({},{} {}x{} -> {},{} {}x{})",
                LogBytes::new(client.name()),
                old_origin.x,
                old_origin.y,
                old_size.width,
                old_size.height,
                origin.x,
                origin.y,
                size.width,
                size.height
            );
            client.request_redraw_of(ClientFlags::REDRAW_WINDOW | ClientFlags::REDRAW_STATUS);
        });
}

/// Copies terminal facts first, then status and window geometry, sampling a screen only for cursor following.
fn sample_input(server: ServerBorrow<'_>, key: ClientKey) -> Option<ViewportInput> {
    let (session, size, pan_window, pan) = server
        .clients()
        .with_clients(|clients| {
            let client = clients.client(key)?;
            if !client
                .flags()
                .contains(ClientFlags::TERMINAL)
            {
                return None;
            }
            Some((
                client
                    .session_key()
                    .expect("attached client has no session"),
                client
                    .tty()
                    .size(),
                client.pan_window_key(),
                client.pan(),
            ))
        })?;
    let status_lines = soma_ui::status::view::StatusView::new(server.ui()).line_size(key);
    let (window, window_size, active_pane) = current_window(server, session);
    let mut input = ViewportInput {
        size,
        pan_window,
        pan,
        window,
        window_size,
        cursor: None,
        status_lines,
    };
    if input.needs_cursor() {
        input.cursor = visible_cursor(server, active_pane.expect("window has an active pane"));
    }
    Some(input)
}

/// Copies the current window and active pane geometry before releasing the model borrow for screen reads.
fn current_window(
    server: ServerBorrow<'_>,
    session: SessionKey,
) -> (WindowKey, Size, Option<(PaneKey, Point<i32>)>) {
    server
        .mux()
        .with_registry(|registry| {
            let session = registry
                .session(session)
                .expect("attached session is live");
            let current = session
                .current_key()
                .expect("attached session has a current window");
            let current = registry
                .winlink(current)
                .expect("current winlink is live");
            let key = current
                .window_key()
                .expect("linked window");
            let window = registry
                .window(key)
                .expect("linked window is live");
            let active = window
                .active_key()
                .map(|key| {
                    let pane = registry
                        .pane(key)
                        .expect("active pane is live");
                    (key, pane.position())
                });
            (key, window.size(), active)
        })
}

/// Samples the initialized mode screen or base screen, preserving cursor visibility and pane offsets.
fn visible_cursor(server: ServerBorrow<'_>, (pane, position): (PaneKey, Point<i32>)) -> Option<Point> {
    server
        .visible_screens()
        .read(pane, |screen| {
            if !screen
                .mode()
                .contains(ScreenMode::CURSOR)
            {
                return None;
            }
            let cursor = screen.cursor();
            Some(Point {
                x: position.x as u32 + cursor.x,
                y: position.y as u32 + cursor.y,
            })
        })
        .expect("active pane is live")
}

/// Updates a captured list of registered clients whose session currently shows this window.
/// Ports `tty_update_window_offset()`, including clients showing links through other sessions.
pub(crate) fn update_window(server: ServerBorrow<'_>, window: WindowKey) {
    let clients = server
        .clients()
        .with_registry_and_clients(|models, clients| {
            let client_keys = clients.client_keys();
            client_keys
                .into_iter()
                .filter(|&client| {
                    clients
                        .client_current_window(models, client)
                        .is_some_and(|current| current.key() == Some(window))
                })
                .collect::<Vec<_>>()
        });
    for key in clients {
        update_client(server, key);
    }
}

/// Handles only the matching window-offset deadline; arming/disarming remains with terminal dispatch.
/// Ports `screen_write_offset_timer()` without changing its client fan-out point.
pub fn screen_write_handle_offset_due(server: ServerBorrow<'_>, key: WindowKey, due: DueDeadline) {
    if due.owner != DeadlineOwner::Window(key) || due.kind != DeadlineKind::WindowOffset {
        return;
    }
    update_window(server, key);
}

#[cfg(test)]
mod tests {
    use soma_emulator::screen::screen::Screen;
    use soma_kernel::geometry::Rect;

    use super::*;
    use crate::test_fixtures as S;

    mod panning {
        use super::*;
        use crate::{pane_create, session_links, window_lifecycle};

        /// A current window larger than a terminal, with a registered active pane.
        fn current_window_fixture(server: ServerBorrow<'_>) -> (SessionKey, WindowKey) {
            use soma_config::options::schema::OptionScope;
            use soma_config::options::table::OPTIONS_TABLE;

            let mux = server.mux();
            let globals = mux.globals();
            for definition in OPTIONS_TABLE {
                // Command defaults parse aliases and would re-enter the borrowed option store.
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
            let session = S::session(server, b"viewport");
            let window = window_lifecycle::create_window(server, 100, 50, 0, 0);
            let link = session_links::attach(server, session, window, 0).unwrap();
            mux.with_registry_mut(|registry| {
                registry
                    .session_mut(session)
                    .unwrap()
                    .set_current_key(Some(link));
            });
            let pane = pane_create::add_pane(server, window, None, 0, Default::default());
            mux.with_registry_mut(|registry| {
                registry
                    .window_mut(window)
                    .unwrap()
                    .set_active(Some(pane));
            });
            (session, window)
        }

        /// Given an attached client panned past its window, when updated, then pan, view and redraw agree.
        #[test]
        fn client_update_commits_clamped_pan_and_requests_redraw() {
            // Given
            let fixture = S::ServerFixture::new();
            let (session, window) = current_window_fixture(fixture.borrow());
            let key = fixture
                .ui()
                .client_with(b"viewport\xff", ClientFlags::TERMINAL | ClientFlags::READ_ONLY, Some(session));
            fixture
                .borrow()
                .clients()
                .with_clients_mut(|clients| {
                    let client = clients
                        .client_mut(key)
                        .unwrap();
                    client.set_pan_window_key(Some(window));
                    client.set_pan(Point {
                        x: 90,
                        y: 45,
                    });
                    let tty = client.tty_mut();
                    tty.set_size(
                        Size {
                            width: 40,
                            height: 20,
                        },
                        tty.cell_pixels(),
                    );
                });

            // When
            update_client(fixture.borrow(), key);

            // Then
            fixture
                .borrow()
                .clients()
                .with_clients(|clients| {
                    let client = clients
                        .client(key)
                        .unwrap();
                    let expected = Rect {
                        origin: Point {
                            x: 60,
                            y: 30,
                        },
                        size: Size {
                            width: 40,
                            height: 20,
                        },
                    };
                    assert_eq!(client.pan(), expected.origin, "clamped pan was not committed");
                    assert_eq!(client.pan_window_key(), Some(window), "pan ownership changed");
                    assert_eq!(
                        client
                            .tty()
                            .window_view(),
                        (true, expected),
                        "cached viewport differs from pan"
                    );
                    assert!(
                        client
                            .flags()
                            .contains(
                                ClientFlags::READ_ONLY | ClientFlags::REDRAW_WINDOW | ClientFlags::REDRAW_STATUS
                            ),
                        "redraw lost existing client flags"
                    );
                });
        }

        /// Given a mode cursor outside the terminal, when its mode is popped, then the view follows the base cursor.
        #[test]
        fn mode_cursor_steers_the_view() {
            use soma_ui::mode::clock::clock_mode::{ClockMode, WINDOW_CLOCK_MODE};
            use soma_ui::mode::descriptor::ModeInitArgs;

            use crate::pane_mode;
            // Given
            let fixture = S::ServerFixture::new();
            let (session, window) = current_window_fixture(fixture.borrow());
            let pane = fixture
                .borrow()
                .mux()
                .with_registry_mut(|registry| {
                    registry
                        .session_mut(session)
                        .unwrap()
                        .set_status_geometry(2, 1);
                    let window = registry
                        .window(window)
                        .unwrap();
                    window
                        .active_key()
                        .unwrap()
                });
            let key = fixture
                .ui()
                .client_with(b"viewport", ClientFlags::TERMINAL, Some(session));
            let clients = fixture
                .borrow()
                .clients();
            clients.with_clients_mut(|clients| {
                let tty = clients
                    .client_mut(key)
                    .unwrap()
                    .tty_mut();
                tty.set_size(
                    Size {
                        width: 40,
                        height: 20,
                    },
                    tty.cell_pixels(),
                );
            });
            let mut screen = Screen::default();
            screen.init(
                fixture
                    .borrow()
                    .ui()
                    .screen_resources(),
                100,
                50,
                0,
            );
            screen.set_cursor(Point {
                x: 70,
                y: 40,
            });
            assert!(pane_mode::enter(
                fixture.borrow(),
                pane,
                None,
                &WINDOW_CLOCK_MODE,
                |context, _| {
                    let order = context
                        .ui()
                        .mux()
                        .deadlines()
                        .new_deadline_order();
                    context.install_state(
                        ClockMode::new(
                            Some(Box::new(screen)),
                            0,
                            order,
                            context
                                .id()
                                .deadline_owner(),
                        ),
                        false,
                    );
                    true
                },
                ModeInitArgs {
                    item: None,
                    target: None,
                    arguments: None
                },
                false,
            ));

            // When / Then
            let server = fixture.borrow();
            update_client(server, key);
            let (bigger, area) = clients.with_clients(|clients| {
                let client = clients
                    .client(key)
                    .unwrap();
                client
                    .tty()
                    .window_view()
            });
            assert!(bigger, "mode cursor still belongs to an oversized window");
            assert_eq!(
                area.origin,
                Point {
                    x: 60,
                    y: 32
                },
                "mode cursor sets the viewport origin"
            );

            pane_mode::reset_pane(server, pane);
            update_client(server, key);
            let (bigger, area) = clients.with_clients(|clients| {
                let client = clients
                    .client(key)
                    .unwrap();
                client
                    .tty()
                    .window_view()
            });
            assert!(bigger, "popping a mode does not resize the window");
            assert_eq!(area.origin, Point::default(), "base cursor restores the viewport origin");
        }

        /// An unchanged area still commits clamped pan and the bigger flag without adding redraw flags.
        #[test]
        fn unchanged_area_commits_pan_and_bigger_without_redraw() {
            let fixture = S::ServerFixture::new();
            let (session, window) = current_window_fixture(fixture.borrow());
            let key = fixture
                .ui()
                .client_with(b"viewport", ClientFlags::TERMINAL | ClientFlags::READ_ONLY, Some(session));
            fixture
                .borrow()
                .clients()
                .with_clients_mut(|clients| {
                    let client = clients
                        .client_mut(key)
                        .unwrap();
                    client.set_pan_window_key(Some(window));
                    client.set_pan(Point {
                        x: 90,
                        y: 45,
                    });
                    let tty = client.tty_mut();
                    tty.set_size(
                        Size {
                            width: 40,
                            height: 20,
                        },
                        tty.cell_pixels(),
                    );
                    let _ = TtyViewport {
                        window_bigger: false,
                        area: Rect {
                            origin: Point {
                                x: 60,
                                y: 30,
                            },
                            size: Size {
                                width: 40,
                                height: 20,
                            },
                        },
                    }
                    .apply(tty);
                });

            update_client(fixture.borrow(), key);

            fixture
                .borrow()
                .clients()
                .with_clients(|clients| {
                    let client = clients
                        .client(key)
                        .unwrap();
                    assert_eq!(
                        client.pan(),
                        Point {
                            x: 60,
                            y: 30
                        }
                    );
                    assert_eq!(client.pan_window_key(), Some(window));
                    assert!(
                        client
                            .tty()
                            .window_view()
                            .0
                    );
                    assert_eq!(client.flags(), ClientFlags::TERMINAL | ClientFlags::READ_ONLY);
                });
        }
    }

    /// Non-terminal clients return before session/status/model lookups, even without an attached session.
    #[test]
    fn non_terminal_update_skips_sampling() {
        let fixture = S::ServerFixture::new();
        let key = fixture
            .ui()
            .client_with(b"control", ClientFlags::CONTROL, None);
        let before = fixture
            .borrow()
            .clients()
            .with_clients(|clients| {
                let client = clients
                    .client(key)
                    .unwrap();
                client
                    .tty()
                    .window_view()
            });

        update_client(fixture.borrow(), key);

        fixture
            .borrow()
            .clients()
            .with_clients(|clients| {
                let client = clients
                    .client(key)
                    .unwrap();
                assert_eq!(client.flags(), ClientFlags::CONTROL);
                assert_eq!(
                    client
                        .tty()
                        .window_view(),
                    before
                );
            });
    }
}
