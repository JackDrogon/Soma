use soma_command::command_borrow::CommandBorrow;
use soma_kernel::model_key::{PaneKey, WindowKey};
use soma_language::args::Args;
use soma_mux::window::flags::WindowFlags;
use soma_server::server_actions::ServerActions;
use soma_server::window_zoom;
use soma_ui::mode::list::mode_tree::ModeTree;

/// Applies `-Z` to a list mode and records the window's prior zoom for restoration on close.
/// Port of `mode_tree_zoom()`; without `-Z`, close leaves window zoom unchanged.
/// The prior state is recorded before zooming, which requires a registered mode pane.
pub(crate) fn zoom_tree(command: CommandBorrow<'_>, tree: &ModeTree, arguments: Option<&Args>) {
    if !arguments.is_some_and(|arguments| arguments.flag_count(b'Z') != 0) {
        tree.set_zoomed(None);
        return;
    }
    let pane = tree
        .pane_handle()
        .key()
        .expect("mode pane key");
    let (window, zoomed) = command
        .mux()
        .with_registry(|registry| {
            let mode_pane = registry
                .pane(pane)
                .expect("mode pane");
            let window = mode_pane
                .window_key()
                .expect("mode window key");
            let flags = registry
                .window(window)
                .expect("mode window")
                .flags();
            (window, flags.contains(WindowFlags::ZOOMED))
        });
    tree.set_zoomed(Some(zoomed));
    if !zoomed {
        zoom_pane(command, pane, window);
    }
}

/// Zooms a mode's pane in its window and schedules a window redraw when the layout changed.
/// Shared by list modes and the switcher, whose callers decide from the sampled prior zoom.
pub(crate) fn zoom_pane(command: CommandBorrow<'_>, pane: PaneKey, window: WindowKey) {
    if window_zoom::zoom(command.server(), pane) {
        ServerActions::new(command.server()).redraw_window(window);
    }
}

#[cfg(test)]
mod tests {
    use soma_language::args::Args;
    use soma_mux::window::flags::WindowFlags;
    use soma_ui::mode::customize::customize_mode_state::CustomizeModeState;

    use super::zoom_tree;
    use crate::test_fixtures::root::PaneFixture;

    /// The mode zoom use case marks the displayed window for a full redraw after changing its layout.
    #[test]
    fn mode_zoom_requests_a_full_window_redraw() {
        use soma_kernel::client_flags::ClientFlags;
        use soma_runtime::runtime_startup;
        use soma_server::pane_create;

        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = PaneFixture::new(1);
        let core = fixture.core();
        let clients = core.client_borrow();
        let pane = fixture.pane();
        let window = core
            .mux_borrow()
            .with_registry(|registry| {
                let pane = registry
                    .pane(pane)
                    .unwrap();
                pane.window_key()
                    .unwrap()
            });
        pane_create::add_pane(core.server_borrow(), window, Some(pane), 0, Default::default());
        let client = clients.with_clients(|clients| clients.client_keys()[0]);
        clients.with_clients_mut(|clients| {
            clients
                .client_mut(client)
                .unwrap()
                .apply_flags(ClientFlags::empty(), ClientFlags::ALL_REDRAW);
        });
        super::zoom_pane(core.command_borrow(), pane, window);
        clients.with_clients(|clients| {
            let client = clients
                .client(client)
                .unwrap();
            assert!(
                client
                    .flags()
                    .contains(ClientFlags::ALL_REDRAW)
            );
        });
    }

    /// Given requested or pre-existing zoom, when the tree exits, then only tree-owned zoom is undone.
    #[test]
    fn exiting_preserves_only_preexisting_zoom() {
        use soma_mux::target_navigator::SessionChoice;
        use soma_server::{pane_create, pane_mode, window_zoom};
        use soma_test_harness::local_runtime;
        use soma_ui::mode::customize::lifecycle::WINDOW_CUSTOMIZE_MODE;
        use soma_ui::mode::modes::Modes;

        use crate::mode::entry::ModeEntry;
        local_runtime::run_local(|| async {
            for (requested, already_zoomed) in [(false, false), (false, true), (true, false), (true, true)] {
                // Given
                let fixture = PaneFixture::new(0);
                let core = fixture.core();
                let mux = core.mux_borrow();
                let pane = fixture.pane();
                let window = mux.with_registry(|registry| {
                    registry
                        .pane(pane)
                        .unwrap()
                        .window_key()
                        .unwrap()
                });
                pane_create::add_pane(core.server_borrow(), window, Some(pane), 0, Default::default());
                if already_zoomed {
                    assert!(window_zoom::zoom(core.server_borrow(), pane));
                }
                let target = mux.with_registry(|registry| {
                    registry
                        .targets()
                        .pane_target(pane, SessionChoice::MostRecent)
                        .unwrap()
                });
                let mut initial = Args::default();
                assert!(ModeEntry::new(core.command_borrow()).set_pane(
                    pane,
                    None,
                    &WINDOW_CUSTOMIZE_MODE,
                    None,
                    Some(&target),
                    Some(&mut initial),
                ));
                let tree = Modes::new(core.ui_borrow())
                    .with_current(pane, |context| {
                        context
                            .state::<CustomizeModeState>()
                            .borrow()
                            .tree()
                            .clone()
                    })
                    .unwrap();
                let mut arguments = Args::default();
                if requested {
                    arguments.set(b'Z', None, false);
                }
                // When
                zoom_tree(core.command_borrow(), &tree, Some(&arguments));
                assert_eq!(
                    mux.with_registry(|registry| {
                        registry
                            .window(window)
                            .unwrap()
                            .flags()
                            .contains(WindowFlags::ZOOMED)
                    }),
                    requested || already_zoomed
                );
                pane_mode::reset_pane(core.server_borrow(), pane);
                // Then
                assert_eq!(
                    mux.with_registry(|registry| {
                        registry
                            .window(window)
                            .unwrap()
                            .flags()
                            .contains(WindowFlags::ZOOMED)
                    }),
                    already_zoomed,
                    "requested={requested}, already={already_zoomed}"
                );
            }
        })
        .unwrap();
    }
}
