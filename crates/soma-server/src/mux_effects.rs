use soma_events::payload::window_notifications::prepare_alert;
use soma_mux::mux_effects::{MuxEffect, MuxEffects, MuxNotice};

use super::server_borrow::ServerBorrow;
use crate::event_dispatch;
use crate::input_effects::invalidate;

/// Executes domain effects in recorded order at a use case's original C effect point.
/// Notification preparation and synchronous delivery stay adjacent, outside every model borrow.
///
/// # Panics
/// Debug builds reject held registry borrows; notice targets must remain live through execution.
pub fn flush(server: ServerBorrow<'_>, effects: &mut MuxEffects) {
    let mux = server.mux();
    mux.mux()
        .assert_registry_unborrowed();
    for effect in effects.drain() {
        match effect {
            MuxEffect::Notice(MuxNotice::Alert {
                kind,
                winlink,
            }) => {
                let notice = prepare_alert(mux, kind, winlink);
                event_dispatch::fire(server, notice);
            }
            MuxEffect::Invalidate(invalidation) => invalidate(server, invalidation),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::test_fixtures as S;

    #[test]
    fn moving_floating_pane_redraws_damage_without_untouched_rows() {
        use soma_cell::geometry::Rect;
        use soma_emulator::input::parser::input_parser::InputOwner;
        use soma_emulator::pane_screens;
        use soma_mux::layout::layout_tree;
        use soma_mux::window::layout_types::LayoutGeometry;
        use soma_mux::window::windows::Windows;
        use soma_mux::{mux_effects as soma_mux_mux_effects, spawn};
        use soma_runtime::runtime_startup;
        use soma_ui::redraw::screen_redraw::ScreenRedraw;

        use crate::layout_fix::fix_panes;
        use crate::{mux_effects, pane_create, pane_input};

        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = S::PaneFixture::new(1);
        let server = fixture
            .fixture()
            .borrow();
        let mux = server.mux();
        let client = server
            .clients()
            .with_clients(|clients| clients.client_keys()[0]);
        fixture.parse(b"UNTOUCHED\r\nBODY\r\nBODY\r\nBODY");
        let window = mux.with_registry(|registry| {
            registry
                .pane(fixture.pane())
                .unwrap()
                .window_key()
                .unwrap()
        });
        let floating = pane_create::add_pane(server, window, None, 0, spawn::flags::SpawnFlags::FLOATING);
        let cell = mux.with_registry_mut(|registry| {
            let window = registry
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
            window
                .layout_mut()
                .set_pane(cell, Some(floating));
            window.move_pane_in_z_order(floating, 0);
            registry
                .pane_mut(floating)
                .unwrap()
                .set_layout_cell(Some(cell));
            cell
        });
        fix_panes(server, window, None);
        let parser = S::reply_parser(server, InputOwner::Pane(floating));
        mux.with_registry_and_screens_mut(|_, screens| {
            screens
                .get_mut(floating)
                .unwrap()
                .install_input_parser(parser);
        });
        pane_input::parse_buffer(server, floating, b"FLOAT");
        mux.screens()
            .remove_flags(
                floating,
                pane_screens::ScreenFlags::REDRAW | pane_screens::ScreenFlags::REDRAWSCROLLBAR,
            );
        ScreenRedraw::new(server.ui()).screen(client);
        let before = fixture
            .tty_bytes(0)
            .len();
        let old = mux.with_registry_mut(|registry| {
            let pane = registry
                .pane(floating)
                .unwrap();
            let old = Rect {
                origin: pane.position(),
                size: pane.size(),
            };
            registry
                .window_mut(window)
                .unwrap()
                .layout_mut()
                .set_xoff(cell, 7);
            old
        });
        fix_panes(server, window, None);
        let mut fx = soma_mux_mux_effects::MuxEffects::new();
        Windows::new(mux).redraw_floating_pane(floating, old, &mut fx);
        mux_effects::flush(server, &mut fx);
        ScreenRedraw::new(server.ui()).damage(client);
        let bytes = fixture.tty_bytes(0);
        let damage = &bytes[before..];
        assert!(
            damage
                .windows(5)
                .any(|bytes| bytes == b"FLOAT")
        );
        assert!(
            !damage
                .windows(9)
                .any(|bytes| bytes == b"UNTOUCHED")
        );
        mux.with_registry(|registry| {
            assert!(
                !registry
                    .window(window)
                    .unwrap()
                    .damage()
                    .is_empty()
            )
        });
    }

    mod scrollbar {
        use soma_client::client_flags::ClientFlags;
        use soma_mux::mux_effects::MuxEffects;
        use soma_mux::window::panes::Panes;

        use super::S;

        /// Visibility transitions and expiry redraw the displaying client; hidden and disabled paths do not.
        #[test]
        fn visibility_and_expiry_request_exact_window_redraw() {
            use std::time::Duration;

            use soma_mux::window::appearance::{ScrollbarMode, ScrollbarPosition};
            use soma_runtime::runtime_startup;

            use crate::mux_effects;
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = S::PaneFixture::new(1);
            let server = fixture
                .fixture()
                .borrow();
            let mux = server.mux();
            let clients = server.clients();
            let pane = fixture.pane();
            let window = mux.with_registry(|registry| {
                let pane = registry
                    .pane(pane)
                    .unwrap();
                pane.window_key()
                    .unwrap()
            });
            let client = clients.with_clients(|clients| clients.client_keys()[0]);
            mux.with_registry_mut(|registry| {
                registry
                    .window_mut(window)
                    .unwrap()
                    .set_scrollbar(ScrollbarMode::AutoHide, ScrollbarPosition::Right)
            });
            for operation in 0..6 {
                clients.with_clients_mut(|clients| {
                    clients
                        .client_mut(client)
                        .unwrap()
                        .apply_flags(ClientFlags::empty(), ClientFlags::ALL_REDRAW)
                });
                let mut fx = MuxEffects::new();
                match operation {
                    0 | 2 => Panes::new(mux).show_scrollbar(pane, false, &mut fx),
                    1 | 4 => Panes::new(mux).hide_scrollbar(pane, &mut fx),
                    3 => {
                        Panes::new(mux).start_scrollbar_timer(pane);
                        let now = mux
                            .timers()
                            .now()
                            + Duration::from_secs(60);
                        let records = server
                            .mux()
                            .timers()
                            .records();
                        let cutoff = records
                            .borrow()
                            .revision_cutoff();
                        let due = records
                            .borrow_mut()
                            .pop_due(now, cutoff)
                            .unwrap();
                        Panes::new(mux).handle_scrollbar_due(pane, due, &mut fx);
                    }
                    5 => Panes::new(mux).redraw_scrollbar(pane),
                    _ => unreachable!(),
                }
                mux_effects::flush(server, &mut fx);
                clients.with_clients(|clients| {
                    assert_eq!(
                        clients
                            .client(client)
                            .unwrap()
                            .flags()
                            & ClientFlags::ALL_REDRAW,
                        if operation < 4 {
                            ClientFlags::ALL_REDRAW
                        } else {
                            ClientFlags::empty()
                        }
                    );
                });
            }
        }
    }

    mod links {
        /// Only links with alert changes refresh their containing session; visits survive every pass.
        #[test]
        fn clearing_alerts_refreshes_only_changed_sessions_in_link_order() {
            use soma_cell::geometry::Size;
            use soma_client::client_flags::ClientFlags;
            use soma_emulator::invalidation::Invalidation;
            use soma_mux::alerts::{ALERT_RULES, Alerts};
            use soma_mux::mux_effects::{MuxEffect, MuxEffects};
            use soma_mux::session::sessions::Sessions;
            use soma_mux::window::flags::WinLinkFlags;
            use soma_mux::window::windows::Windows;

            use crate::{mux_effects as server_mux_effects, session_links, test_fixtures as S};
            let fixture = S::ServerFixture::new();
            let server = fixture.borrow();
            let mux = server.mux();
            let window = S::window(server, Size::default());
            let current_window = S::window(server, Size::default());
            let mut links = Vec::new();
            let mut clients = Vec::new();
            for (index, flags) in [WinLinkFlags::BELL, WinLinkFlags::empty(), WinLinkFlags::ACTIVITY]
                .into_iter()
                .enumerate()
            {
                let session = S::session(server, format!("alert-witness-{index}").as_bytes());
                let link = session_links::attach(server, session, window, 0).unwrap();
                let sessions = Sessions::new(mux);
                let current = sessions
                    .link_window(session, current_window, 1)
                    .unwrap();
                sessions.commit_current(session, Some(link));
                sessions.commit_current(session, Some(current));
                if !flags.is_empty() {
                    let mut effects = MuxEffects::new();
                    Alerts::new(mux).step_link(link, &ALERT_RULES[usize::from(index == 2)], &mut effects);
                    // Preparing the scene must not deliver its alert invalidations.
                    let _ = effects
                        .drain()
                        .count();
                }
                links.push(link);
                clients.push(
                    fixture
                        .ui()
                        .client_with(b"alert-witness", ClientFlags::empty(), Some(session)),
                );
            }
            let mut fx = MuxEffects::new();
            Windows::new(mux).clear_link_flags(links[0], &mut fx);
            let invalidations: Vec<_> = fx
                .drain()
                .map(|effect| match effect {
                    MuxEffect::Invalidate(invalidation) => invalidation,
                    MuxEffect::Notice(_) => panic!("clearing alerts must only invalidate status"),
                })
                .collect();
            let expected = mux.with_registry(|registry| {
                [links[0], links[2]].map(|link| {
                    let owner = registry
                        .winlink(link)
                        .unwrap();
                    Invalidation::StatusSession(
                        owner
                            .session_key()
                            .unwrap(),
                    )
                })
            });
            assert_eq!(invalidations, expected);
            // Draining consumes effects. Recreate the same real alert transition for the executor assertion.
            for (link, rule) in [(links[0], &ALERT_RULES[0]), (links[2], &ALERT_RULES[1])] {
                Alerts::new(mux).step_link(link, rule, &mut fx);
            }
            let _ = fx
                .drain()
                .count();
            Windows::new(mux).clear_link_flags(links[0], &mut fx);
            server_mux_effects::flush(server, &mut fx);
            for (index, client) in clients
                .into_iter()
                .enumerate()
            {
                server
                    .clients()
                    .with_clients(|clients| {
                        let expected = if index == 1 {
                            ClientFlags::empty()
                        } else {
                            ClientFlags::REDRAW_STATUS
                        };
                        assert_eq!(
                            clients
                                .client(client)
                                .unwrap()
                                .flags()
                                & ClientFlags::ALL_REDRAW,
                            expected
                        );
                    });
            }
            mux.with_registry(|registry| {
                assert_eq!(
                    registry
                        .window(window)
                        .unwrap()
                        .winlinks(),
                    links
                );
                for link in links {
                    assert_eq!(
                        registry
                            .winlink(link)
                            .unwrap()
                            .flags(),
                        WinLinkFlags::VISITED
                    );
                }
            });
        }
    }

    mod zoom_effects {
        use soma_cell::geometry::{Point, Rect, Size};
        use soma_client::client_flags::ClientFlags;
        use soma_mux::mux_effects::MuxEffects;
        use soma_mux::window::appearance::{ScrollbarMode, ScrollbarPosition};
        use soma_mux::window::windows::Windows;

        use super::S;

        /// Old damage is queued before new damage, including the selected scrollbar side and clipped borders.
        #[test]
        fn floating_damage_keeps_old_new_order_and_scrollbar_edges() {
            use crate::{mux_effects, session_links};
            let fixture = S::ServerFixture::new();
            let server = fixture.borrow();
            let mux = server.mux();
            let (window, _, right) = S::split_window(server, 81, 24);
            let pane = S::add_float(server, window, right);
            let session = S::session(server, b"floating-damage");
            session_links::attach(server, session, window, 0).unwrap();
            let client = fixture
                .ui()
                .client_with(b"floating", ClientFlags::empty(), Some(session));
            let old = Rect {
                origin: Point {
                    x: 0,
                    y: 0,
                },
                size: Size {
                    width: 8,
                    height: 3,
                },
            };
            for position in [ScrollbarPosition::Left, ScrollbarPosition::Right] {
                let width = mux.with_registry_mut(|registry| {
                    let owner = registry
                        .window_mut(window)
                        .unwrap();
                    owner.set_scrollbar(ScrollbarMode::On, position);
                    owner.clear_damage();
                    let pane = registry
                        .pane_mut(pane)
                        .unwrap();
                    pane.set_position(Point {
                        x: 60,
                        y: 10,
                    });
                    let style = pane.scrollbar_style();
                    style.scrollbar_width() + style.scrollbar_pad()
                });
                server
                    .clients()
                    .with_clients_mut(|clients| {
                        clients
                            .client_mut(client)
                            .unwrap()
                            .apply_flags(ClientFlags::empty(), ClientFlags::ALL_REDRAW);
                    });
                let mut fx = MuxEffects::new();
                Windows::new(mux).redraw_floating_pane(pane, old, &mut fx);
                mux_effects::flush(server, &mut fx);
                server
                    .clients()
                    .with_clients(|clients| {
                        assert_eq!(
                            clients
                                .client(client)
                                .unwrap()
                                .flags()
                                & ClientFlags::ALL_REDRAW,
                            ClientFlags::REDRAW_STATUS
                        );
                    });
                mux.with_registry(|registry| {
                    let owner = registry
                        .window(window)
                        .unwrap();
                    let left = if position == ScrollbarPosition::Left {
                        width as u32
                    } else {
                        0
                    };
                    let right = if position == ScrollbarPosition::Right {
                        width as u32
                    } else {
                        0
                    };
                    assert_eq!(
                        owner.damage(),
                        &[
                            Rect {
                                origin: Point {
                                    x: 0,
                                    y: 0
                                },
                                size: Size {
                                    width: 9 + right,
                                    height: 4
                                }
                            },
                            Rect {
                                origin: Point {
                                    x: 59 - left,
                                    y: 9
                                },
                                size: Size {
                                    width: 20 + left + right,
                                    height: 8
                                }
                            },
                        ]
                    );
                });
            }
        }
    }
}
