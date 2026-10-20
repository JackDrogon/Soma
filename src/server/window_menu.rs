//! Window-menu installation and close use cases in tmux's `menu.c` order.

use super::ServerBorrow;
use crate::kernel::model_key::{ClientKey, WindowKey};
use crate::mux::layout::layout_invalidate_scene;
use crate::server::{ServerActions, pane_focus};
use crate::ui::overlay::menu::{Menu, MenuDisplayOptions, install_menu, prepare_window_menu, take_menu};

/// Port of `menu_close()`: releases the menu before invalidation, focus restoration and redraw.
/// Cancellation runs outside UI borrows and may remove or replace the owner; a missing menu is a no-op.
pub fn close_menu(server: ServerBorrow<'_>, window: WindowKey) {
    let mux = server.mux();
    // Step 1: cancellation may reenter; no menu borrow survives it.
    if !take_menu(server.ui(), window) {
        return;
    }
    if !mux.with_registry(|registry| {
        registry
            .window(window)
            .is_some()
    }) {
        return;
    }

    // Step 2: focus observers see the removed menu before the full-window redraw request.
    layout_invalidate_scene(mux, window);
    pane_focus::update_window_focus(server, Some(window));
    ServerActions::new(server).redraw_window(window);
}

/// Port of `menu_display()`: prepares the new owner before closing the old one, then installs it.
/// Replacement includes the old menu's focus/redraw effects before the new menu suppresses focus.
/// Returns `None` if no target window is resolved or it disappears during cancellation/installation.
pub fn display_menu(
    server: ServerBorrow<'_>,
    menu: Menu,
    client: ClientKey,
    options: MenuDisplayOptions<'_>,
) -> Option<()> {
    // Step 1: resolve the target and prepare its owner before cancelling the installed menu.
    let window = match options.target {
        Some(target) => target.window,
        None => server
            .clients()
            .with_registry_and_clients(|models, clients| {
                clients
                    .client_current_window(models, client)
                    .and_then(|window| window.key())
            }),
    }?;
    let menu = prepare_window_menu(server.ui(), menu, window, options);

    // Step 2: closing the old menu must restore focus before the new menu is installed.
    close_menu(server, window);
    install_menu(server.ui(), window, menu)?;

    // Step 3: the new menu's scene and focus are committed before requesting redraw.
    layout_invalidate_scene(server.mux(), window);
    pane_focus::update_window_focus(server, Some(window));
    ServerActions::new(server).redraw_window(window);
    Some(())
}

#[cfg(test)]
mod tests {
    use super::{close_menu as menu_close, display_menu as menu_display};
    use crate::events::{Events, probe};
    use crate::kernel::border::BoxLines;
    use crate::kernel::client_flags::ClientFlags;
    use crate::kernel::geometry::Point;
    use crate::ui::overlay::menu::{Menu, MenuDisplayOptions, MenuFlags};
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn replacing_a_menu_restores_focus_before_suppressing_it_again() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let core = crate::app::core::test_support::shared_core();
        let (window, _, client) = super::super::pane_focus::tests::focused_client(&core);
        let install = || {
            assert_eq!(
                menu_display(
                    core.server_borrow(),
                    Menu::new(
                        core.mux_borrow()
                            .widths(),
                        b"focus"
                    ),
                    client,
                    MenuDisplayOptions {
                        flags: MenuFlags::NO_MOUSE,
                        starting_choice: -1,
                        event: None,
                        position: Point::default(),
                        lines: BoxLines::BOX_LINES_SINGLE,
                        styles: [None; 3],
                        target: None,
                        callback: None,
                    }
                ),
                Some(())
            );
        };
        crate::server::pane_focus::update_window_focus(core.server_borrow(), Some(window));
        install();
        let observed = Rc::new(RefCell::new(Vec::new()));
        for event in ["pane-focus-in", "pane-focus-out"] {
            let observed = Rc::clone(&observed);
            Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .add_sink(
                event.as_bytes(),
                probe::sink(move |_| {
                    observed
                        .borrow_mut()
                        .push(event)
                }),
            );
        }
        install();
        assert_eq!(*observed.borrow(), ["pane-focus-in", "pane-focus-out"]);
    }

    #[test]
    fn closing_a_menu_restores_focus_before_requesting_window_redraw() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let core = crate::app::core::test_support::shared_core();
        let (window, _, client) = super::super::pane_focus::tests::focused_client(&core);
        assert_eq!(
            menu_display(
                core.server_borrow(),
                Menu::new(
                    core.mux_borrow()
                        .widths(),
                    b"focus"
                ),
                client,
                MenuDisplayOptions {
                    flags: MenuFlags::NO_MOUSE,
                    starting_choice: -1,
                    event: None,
                    position: Point::default(),
                    lines: BoxLines::BOX_LINES_SINGLE,
                    styles: [None; 3],
                    target: None,
                    callback: None,
                }
            ),
            Some(())
        );
        core.client_borrow()
            .with_clients_mut(|clients| {
                clients
                    .client_mut(client)
                    .unwrap()
                    .apply_flags(ClientFlags::empty(), ClientFlags::ALL_REDRAW)
            });
        let observed = Rc::new(std::cell::Cell::new(false));
        let seen = Rc::clone(&observed);
        Events::new(
            core.events_borrow()
                .dispatch(),
        )
        .add_sink(
            b"pane-focus-in",
            probe::sink(move |context| {
                let clients = context
                    .server()
                    .clients();
                clients.with_clients(|clients| {
                    assert!(
                        !clients
                            .client(client)
                            .unwrap()
                            .flags()
                            .contains(ClientFlags::REDRAW_WINDOW)
                    );
                });
                seen.set(true);
            }),
        );
        menu_close(core.server_borrow(), window);
        assert!(observed.get());
        core.client_borrow()
            .with_clients(|clients| {
                assert!(
                    clients
                        .client(client)
                        .unwrap()
                        .flags()
                        .contains(ClientFlags::REDRAW_WINDOW)
                )
            });
    }
}
