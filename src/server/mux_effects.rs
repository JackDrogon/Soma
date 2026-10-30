use super::ServerBorrow;
use crate::events::payload::window_notifications::prepare_alert;
use crate::mux::{MuxEffect, MuxEffects, MuxNotice};
use crate::server::input_effects::invalidate;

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
                crate::server::event_dispatch::fire(server, notice);
            }
            MuxEffect::Invalidate(invalidation) => invalidate(server, invalidation),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::server::test_support as S;

    #[test]
    fn moving_floating_pane_redraws_damage_without_untouched_rows() {
        use crate::emulator::test_support::grid::view_set_cells;
        use crate::emulator::test_support::pane_screens::remove_flags;
        use crate::kernel::geometry::Rect;
        use crate::mux::test_support::layout_tree;
        use crate::mux::window::Windows;
        use crate::server::layout_fix::fix_panes;
        use crate::ui::redraw::ScreenRedraw;
        use crate::ui::test_support as U;

        let runtime = crate::runtime::build_current_thread().unwrap();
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
        let floating = crate::server::pane_create::add_pane(
            server,
            window,
            None,
            0,
            crate::mux::spawn::SpawnFlags::FLOATING,
        );
        let cell = mux.with_registry_mut(|registry| {
            let window = registry
                .window_mut(window)
                .unwrap();
            let cell = layout_tree::create(window.layout_mut(), None);
            window
                .layout_mut()
                .set_size(cell, 5, 1, 5, 2);
            window
                .layout_mut()
                .set_floating(cell, true);
            layout_tree::make_leaf(window.layout_mut(), cell, floating);
            window.move_pane_in_z_order(floating, 0);
            registry
                .pane_mut(floating)
                .unwrap()
                .set_layout_cell(Some(cell));
            cell
        });
        fix_panes(server, window, None);
        mux.with_registry_and_screens_mut(|_, screens| {
            remove_flags(
                screens
                    .get_mut(floating)
                    .unwrap(),
                crate::emulator::pane_screens::ScreenFlags::REDRAW
                    | crate::emulator::pane_screens::ScreenFlags::REDRAWSCROLLBAR,
            );
            view_set_cells(
                screens
                    .get_mut(floating)
                    .unwrap()
                    .base_mut()
                    .grid_mut(),
                0,
                0,
                &crate::kernel::cell::GRID_DEFAULT_CELL,
                b"FLOAT",
            );
        });
        U::screen_redraw::draw_all(server.ui(), client);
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
        let mut fx = crate::mux::MuxEffects::new();
        Windows::new(mux).redraw_floating_pane(floating, old, &mut fx);
        crate::server::mux_effects::flush(server, &mut fx);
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
        use super::S;
        use crate::deadline::{DeadlineKind, DeadlineOwner};
        use crate::kernel::client_flags::ClientFlags;
        use crate::mux::MuxEffects;
        use crate::mux::window::Panes;

        /// Visibility transitions and expiry redraw the displaying client; hidden and disabled paths do not.
        #[test]
        fn visibility_and_expiry_request_exact_window_redraw() {
            use crate::mux::window::{ScrollbarMode, ScrollbarPosition};
            let runtime = crate::runtime::build_current_thread().unwrap();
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
                        let order = mux.with_registry(|registry| {
                            let pane = registry
                                .pane(pane)
                                .unwrap();
                            crate::mux::test_support::pane::scrollbar_deadline_order(pane).unwrap()
                        });
                        let now = tokio::time::Instant::now();
                        mux.deadlines()
                            .arm(DeadlineOwner::Pane(pane), DeadlineKind::PaneScrollbar, order, now);
                        let deadlines = server
                            .mux()
                            .deadlines();
                        let cutoff = deadlines
                            .records()
                            .borrow()
                            .revision_cutoff();
                        let due = deadlines
                            .records()
                            .borrow_mut()
                            .pop_due(now, cutoff)
                            .unwrap();
                        Panes::new(mux).handle_scrollbar_due(pane, due, &mut fx);
                    }
                    5 => Panes::new(mux).redraw_scrollbar(pane),
                    _ => unreachable!(),
                }
                crate::server::mux_effects::flush(server, &mut fx);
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
        use super::S;
        use crate::kernel::invalidation::Invalidation;
        use crate::mux::window::{WinLinkFlags, Windows};
        use crate::mux::{MuxEffect, MuxEffects};

        /// Only links with alert changes refresh their containing session; visits survive every pass.
        #[test]
        fn clearing_alerts_refreshes_only_changed_sessions_in_link_order() {
            use crate::kernel::client_flags::ClientFlags;
            let fixture = S::ServerFixture::new();
            let server = fixture.borrow();
            let mux = server.mux();
            let window = crate::mux::test_support::quiet_window(mux);
            let mut links = Vec::new();
            let mut clients = Vec::new();
            for (index, flags) in [WinLinkFlags::BELL, WinLinkFlags::empty(), WinLinkFlags::ACTIVITY]
                .into_iter()
                .enumerate()
            {
                let session = crate::mux::test_support::register_session(mux, index as u32, b"alert-witness", 0);
                let link = crate::server::session_links::attach(server, session, window, 0).unwrap();
                mux.with_registry_mut(|registry| {
                    let owner = registry
                        .winlink_mut(link)
                        .unwrap();
                    crate::mux::test_support::win_link::add_alerts(owner, flags);
                    crate::mux::test_support::win_link::mark_visited(owner);
                });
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
            for invalidation in invalidations {
                crate::mux::test_support::mux_effects::push(&mut fx, MuxEffect::Invalidate(invalidation));
            }
            crate::server::mux_effects::flush(server, &mut fx);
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
        use super::S;
        use crate::kernel::client_flags::ClientFlags;
        use crate::kernel::geometry::{Point, Rect, Size};
        use crate::mux::MuxEffects;
        use crate::mux::window::{ScrollbarMode, ScrollbarPosition, Windows};

        /// Old damage is queued before new damage, including the selected scrollbar side and clipped borders.
        #[test]
        fn floating_damage_keeps_old_new_order_and_scrollbar_edges() {
            let fixture = S::ServerFixture::new();
            let server = fixture.borrow();
            let mux = server.mux();
            let (window, _, right) = S::split_window(server, 81, 24);
            let pane = S::add_float(server, window, right);
            let session = S::session(server, b"floating-damage");
            crate::server::session_links::attach(server, session, window, 0).unwrap();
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
                            .apply_flags(
                                crate::kernel::client_flags::ClientFlags::empty(),
                                crate::kernel::client_flags::ClientFlags::ALL_REDRAW,
                            );
                    });
                let mut fx = MuxEffects::new();
                Windows::new(mux).redraw_floating_pane(pane, old, &mut fx);
                crate::server::mux_effects::flush(server, &mut fx);
                server
                    .clients()
                    .with_clients(|clients| {
                        assert_eq!(
                            clients
                                .client(client)
                                .unwrap()
                                .flags()
                                & crate::kernel::client_flags::ClientFlags::ALL_REDRAW,
                            crate::kernel::client_flags::ClientFlags::REDRAW_STATUS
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
