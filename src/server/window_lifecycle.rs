//! Lifecycle of window model objects: creation, reference release, destruction and storage reclamation.

use crate::deadline::DeadlineOwner;
use crate::events::payload::window_notifications::{prepare_window_closed, prepare_window_link_closed};
use crate::kernel::DeferredFree;
use crate::kernel::model_key::{PaneKey, WinLinkKey, WindowKey};
use crate::kernel::target::ResolvedTarget;
use crate::mux::SessionChoice;
use crate::mux::window::Windows;
use crate::mux::window::{PaneCloseAction, Panes, WinLinkMap};
use crate::platform::log::LogBytes;
use crate::server::ServerBorrow;
use crate::server::pane_prompt::clear_prompt;
use crate::ui::overlay::menu::take_menu;

/// Port of `window_create()`: pairs the indexed model with UI before queuing initial activity.
pub fn create_window(server: ServerBorrow<'_>, width: u32, height: u32, xpixel: u32, ypixel: u32) -> WindowKey {
    // Step 1: create and index the mux owner with its option policy and timer ranks.
    let windows = Windows::new(server.mux());
    let window = windows.register_window(width, height, xpixel, ypixel);
    // Step 2: presentation must exist before activity can retain and queue the window.
    server
        .ui()
        .windows()
        .register(window);
    windows.finish_window_creation(window);
    window
}

/// Storage-free boundary of `window_destroy()`, deferred until the last retained pane has gone.
pub(crate) fn reclaim_window_storage(server: ServerBorrow<'_>, window: WindowKey) {
    // Step 1: leave live or retained-parent storage and its UI untouched.
    let Some(mut owner) = Windows::new(server.mux()).reclaim_window_storage(window) else {
        return;
    };
    // Step 2: cancellation may re-enter, so retire UI outside its borrow before dropping the model.
    drop(
        server
            .ui()
            .windows()
            .take(window),
    );
    for monitor in owner
        .options_mut()
        .take_monitors()
    {
        crate::events::hooks::release_hook_monitor(
            server
                .control()
                .events(),
            monitor,
        );
    }
    drop(owner);
}

/// Port of `window_pane_free()`: explicitly releases companions before their destroyed parent.
pub fn reclaim_pane(server: ServerBorrow<'_>, pane: PaneKey) {
    let mux = server.mux();
    // Step 1: pinned storage survives; a reclaimable pane leaves all three stores together.
    let Some(mut retired) = Panes::new(mux).take_reclaimable_pane(pane) else {
        return;
    };
    let parent = retired
        .owner
        .window_key();
    retired.free_screens();
    // Step 2: UI destruction precedes process/model destruction and runs outside every store borrow.
    let mut ui = server
        .ui()
        .panes()
        .take(pane);
    if let Some(ui) = ui.as_mut() {
        ui.border_status_line_mut()
            .cache_expanded(None);
    }
    drop(ui);
    drop(retired.process);
    for monitor in retired
        .owner
        .options_mut()
        .take_monitors()
    {
        crate::events::hooks::release_hook_monitor(
            server
                .control()
                .events(),
            monitor,
        );
    }
    drop(retired.owner);
    // Step 3: residual parser registration ends at the retired screen record's drop boundary.
    if let Some(screens) = retired
        .screens
        .as_mut()
        && let Some(parser) = screens.take_input_parser()
    {
        server.with_input(None, |input| parser.release(input));
    }
    drop(retired.screens);
    // Step 4: the parent outlives every retained pane, including its parser and screens.
    if let Some(window) = parent {
        let destroyed = mux.with_registry(|registry| {
            registry
                .window_storage(window)
                .expect("pane parent storage must outlive pane")
                .destroyed()
        });
        if destroyed {
            reclaim_window_storage(server, window);
        }
    }
}

/// Releases a temporary pin, announcing the final close while its owner is still readable.
/// Port of `window_remove_ref()`; the live window must have a matching pin.
pub fn release_window(server: ServerBorrow<'_>, window: WindowKey, source: &[u8]) {
    let mux = server.mux();
    let windows = Windows::new(mux);
    // Step 1: sample the reference count before the close notification can re-enter.
    let (id, references) = windows.reference_state(window);
    if references == 1 {
        crate::server::event_dispatch::fire(server, prepare_window_closed(mux, window));
    }
    // Step 2: consume the pin only after synchronous observers return.
    mux.with_registry_mut(|registry| {
        registry
            .unpin_window(window)
            .expect("failed to unpin window");
    });
    let (_, remaining) = windows.reference_state(window);
    crate::log_debug!("window_remove_ref: @{} {}, now {}", id.get(), LogBytes::new(source), remaining);
    if remaining == 0 {
        destroy_window(server, window);
    }
}

/// Releases link ownership after removing the reverse link, before unlinking the session index.
/// Port of the link-reference use of `window_remove_ref()`; requires a retained live window.
fn release_link(server: ServerBorrow<'_>, window: WindowKey, source: &[u8]) {
    let mux = server.mux();
    // Step 1: preserve the final-link target sampling point before the reference decrement.
    let (_, references) = Windows::new(mux).reference_state(window);
    if references == 1 {
        let target = mux
            .with_registry(|registry| {
                registry
                    .targets()
                    .window_target(window, SessionChoice::MostRecent)
            })
            .unwrap_or(ResolvedTarget::EMPTY);
        crate::server::event_dispatch::fire(server, prepare_window_link_closed(mux, window, target));
    }
    // Step 2: consume the reference, then destroy only when every link and pin is gone.
    let remaining = mux
        .with_registry_mut(|registry| {
            if registry
                .release_window_link(window)
                .is_err()
            {
                return None;
            }
            let usage = registry.window_usage(window)?;
            Some(usage.links + usage.pins)
        })
        .unwrap_or_else(|| crate::fatalx!("failed to release window link"));
    let id = mux.with_registry(|registry| {
        registry
            .window(window)
            .expect("released window disappeared")
            .id()
    });
    crate::log_debug!("window_release_link: @{} {}, now {}", id.get(), LogBytes::new(source), remaining);
    if remaining == 0 {
        destroy_window(server, window);
    }
}

/// Rebinds a live link, releasing its old window before retaining the new one.
/// Port of `winlink_set_window()`; rebinding to the same window remains a no-op.
pub fn set_link_window(server: ServerBorrow<'_>, link: WinLinkKey, window: WindowKey) {
    let mux = server.mux();
    let windows = Windows::new(mux);
    // Step 1: identical targets must not release their own last reference.
    let previous = mux.with_registry(|registry| {
        registry
            .winlink(link)
            .expect("registered link disappeared")
            .window_key()
    });
    if previous == Some(window) {
        return;
    }
    // Step 2: remove the reverse membership before notifying or destroying the previous window.
    if let Some(previous) = previous {
        windows.unbind_link(link, previous);
        release_link(server, previous, b"winlink_set_window");
    }
    // Step 3: publish the new relationship and retain its link reference together.
    windows.bind_link(link, window);
}

/// Releases a link's window before removing its live or detached session-map entry.
/// Port of `winlink_remove()`; history/selection repair belongs to the caller, and storage free is deferred.
pub fn remove_link(server: ServerBorrow<'_>, link: WinLinkKey, detached: Option<&mut WinLinkMap>) {
    let mux = server.mux();
    // Step 1: capture the original owner/index before close observers can re-enter.
    let (window, session, index) = mux.with_registry(|registry| {
        let owner = registry
            .winlink(link)
            .expect("removed link disappeared");
        (
            owner.window_key(),
            owner
                .session_key()
                .expect("link owner key"),
            owner.index(),
        )
    });
    if let Some(window) = window {
        Windows::new(mux).unbind_link(link, window);
        release_link(server, window, b"winlink_remove");
    }
    // Step 2: only the supplied map loses the index; the link owner survives until deferred free.
    match detached {
        Some(links) => {
            links.remove(&index);
        }
        None => mux.with_registry_mut(|registry| {
            let owner = registry
                .session_mut(session)
                .expect("link owner disappeared");
            owner
                .windows_mut()
                .remove(&index);
        }),
    }
    mux.defer_free(DeferredFree::WinLink(link));
}

/// Destroys a released window without restoring zoom geometry or publishing layout notifications.
/// Port of `window_destroy()`; pane storage retains its parent until deferred endpoint closure finishes.
fn destroy_window(server: ServerBorrow<'_>, window: WindowKey) {
    let mux = server.mux();
    let windows = Windows::new(mux);
    // Step 1: discard zoom snapshots and public identity before clearing layout.
    windows.prepare_destroy(window);
    windows.clear_destroyed_layout(window);
    // Step 2: menu cancellation must run outside UI borrows, before any pane teardown callback.
    take_menu(server.ui(), window);
    destroy_panes(server, window);
    // Step 3: retire timers and mark the parent before attempting storage reclamation.
    mux.deadlines()
        .remove_owner(DeadlineOwner::Window(window));
    mux.with_registry_mut(|registry| {
        registry
            .window_mut(window)
            .expect("destroyed window disappeared")
            .mark_destroyed()
    });
    reclaim_window_storage(server, window);
}

/// Removes panes in index order, keeping remaining membership readable to teardown callbacks.
/// Port of `window_destroy_panes()`; endpoint closure and storage reclamation remain deferred.
pub fn destroy_panes(server: ServerBorrow<'_>, window: WindowKey) {
    let mux = server.mux();
    // Step 1: history is empty before the ordered teardown snapshot is captured.
    let panes = Windows::new(mux).take_destroyed_panes(window);
    // Step 2: detach each member immediately before its reentrant cleanup, not all at once.
    for pane in panes {
        mux.with_registry_mut(|registry| {
            registry
                .window_mut(window)
                .expect("window disappeared")
                .remove_pane_order(pane)
        });
        destroy_pane(server, pane);
    }
}

/// Detaches pane identity and performs parent-facing cleanup before enqueueing its close barrier.
/// Port of `window_pane_destroy()`; requires pane storage and an undispatched parser.
pub(crate) fn destroy_pane(server: ServerBorrow<'_>, pane: PaneKey) {
    let mux = server.mux();
    // Step 1: complete wait/editor work before identity retirement and parent-facing callbacks.
    crate::server::pane_wait::finish_wait(server, pane);
    // STATUSREADY is only set by record_exit_status, immediately followed by the app's finish_editor.
    crate::server::pane_editor::abandon_editor(server, pane);
    Panes::new(mux).detach_destroyed_pane(pane);
    clear_prompt(server, pane);
    free_pane_modes(server, pane);
    // Step 2: release parser ownership outside all store borrows, then retire timers and pending resizes.
    let parser = mux
        .screens()
        .with_pane_mut(pane, |screens| {
            screens
                .sync_output_mut()
                .clear();
            screens.take_input_parser()
        })
        .flatten();
    if let Some(parser) = parser {
        server.with_input(Some(pane), |input| parser.release(input));
    }
    mux.deadlines()
        .remove_owner(DeadlineOwner::Pane(pane));
    mux.with_pane_process_mut(pane, |record| {
        record
            .io_mut()
            .clear_pending_resizes()
    });
    // Step 3: the existing lifecycle FIFO owns endpoint closure and releases the initial pane pin afterwards.
    Panes::enqueue_pane_lifecycle(mux, pane, PaneCloseAction::Reclaim);
}

/// Frees stacked modes without reset notifications, applying each callback's unzoom at its original point.
/// Port of `window_pane_free_modes()`; selection pins are released after each entry's unzoom.
pub(crate) fn free_pane_modes(server: ServerBorrow<'_>, pane: PaneKey) {
    loop {
        // Step 1: take the stacked entry's identity before its release callback can re-enter.
        let id = server
            .ui()
            .with_pane_ui_mut(pane, |ui| {
                let id = ui.current_mode_id()?;
                ui.remove_mode_from_stack(0);
                Some(id)
            })
            .flatten();
        let Some(id) = id else { return };
        // Step 2: settle the free before continuing with the next stacked entry.
        let mut freed = crate::ui::mode::Modes::new(server.ui()).release_entry(id);
        crate::server::pane_mode::settle_free(server, &mut freed);
    }
}

#[cfg(test)]
mod tests {
    use crate::kernel::border::BoxLines;
    use crate::kernel::geometry::Point;
    use crate::language::CmdList;
    use crate::process::EditorFile;
    use crate::ui::overlay::menu::{Menu, MenuDisplayOptions, MenuFlags, install_menu, prepare_window_menu};
    use crate::ui::pane::prompt::PanePrompt;
    use crate::ui::prompt::options::PromptOptions;
    use crate::ui::prompt::{Prompt, PromptKind};
    use bstr::BString;
    use std::cell::Cell;
    use std::os::unix::ffi::OsStrExt;
    use std::rc::Rc;
    use std::sync::Arc;

    /// Retained children gate parent reclamation; UI teardown precedes process/model destruction.
    #[test]
    fn reclaim_retires_ui_before_process_and_model_and_waits_for_last_pane() {
        let core = crate::app::core::test_support::test_core();
        crate::config::test_support::install_non_command_defaults(&core);
        let server = core.server_borrow();
        let window = super::create_window(server, 80, 24, 0, 0);
        let first = crate::server::pane_create::add_pane(server, window, None, 0, Default::default());
        let last = crate::server::pane_create::add_pane(server, window, Some(first), 0, Default::default());
        let mux = core.mux_borrow();
        let pane_commands = Rc::new(CmdList::new(
            core.client_borrow()
                .queue()
                .list_groups(),
            mux.widths(),
        ));
        let pane_lifetime = Rc::downgrade(&pane_commands);
        let window_commands = Rc::new(CmdList::new(
            core.client_borrow()
                .queue()
                .list_groups(),
            mux.widths(),
        ));
        let window_lifetime = Rc::downgrade(&window_commands);
        mux.with_registry_mut(|registry| {
            let definition = crate::config::options::OptionDef::find(b"default-client-command").unwrap();
            let pane = registry
                .pane_mut(last)
                .unwrap();
            pane.options_mut()
                .set_default(definition, Some(pane_commands));
            let window = registry
                .window_mut(window)
                .unwrap();
            window
                .options_mut()
                .set_default(definition, Some(window_commands));
        });
        let root = crate::app::test_support::new_run_root("reclaim-order");
        let path = root.join("process-owner");
        std::fs::write(&path, b"editor").unwrap();
        mux.with_pane_process_mut(last, |record| {
            assert!(
                record
                    .process_mut()
                    .install_editor(Box::new(EditorFile::new(
                        Some(BString::from(
                            path.as_os_str()
                                .as_bytes()
                        )),
                        42,
                    )))
                    .is_none()
            );
        });
        let retired = Rc::new(Cell::new(false));
        let seen = Rc::clone(&retired);
        let cleanup = Arc::downgrade(&core.shared_state());
        let process_path = path.clone();
        let pane_at_ui_drop = pane_lifetime.clone();
        let callbacks = crate::app::test_support::prompt_release_witness(move || {
            let core = cleanup
                .upgrade()
                .unwrap();
            assert_eq!(
                core.ui_borrow()
                    .with_pane_ui(last, |_| ()),
                None
            );
            assert!(process_path.exists(), "process was dropped before PaneUi");
            assert_eq!(pane_at_ui_drop.strong_count(), 1, "model was dropped before PaneUi");
            seen.set(true);
        });
        let ui = core.ui_borrow();
        let prompt = Prompt::new(
            ui.prompt(),
            PromptOptions {
                continuation: Some(callbacks),
                ..Default::default()
            },
        );
        ui.with_pane_ui_mut(last, |ui| {
            ui.install_prompt(prompt, Rc::new(PanePrompt::new(None, PromptKind::default())))
        });
        let parent_retired = Rc::new(Cell::new(false));
        let parent_seen = Rc::clone(&parent_retired);
        let cleanup = Arc::downgrade(&core.shared_state());
        let parent_at_ui_drop = window_lifetime.clone();
        let child_at_parent_drop = pane_lifetime.clone();
        let process_path = path.clone();
        let menu = prepare_window_menu(
            ui,
            Menu::new(mux.widths(), b"owner"),
            window,
            MenuDisplayOptions {
                flags: MenuFlags::empty(),
                starting_choice: -1,
                event: None,
                position: Point::default(),
                lines: BoxLines::BOX_LINES_SINGLE,
                styles: [None; 3],
                target: None,
                callback: Some(crate::ui::overlay::probe::completion(move |_, _, _| {
                    let core = cleanup
                        .upgrade()
                        .unwrap();
                    assert_eq!(
                        core.ui_borrow()
                            .with_window_ui(window, |_| ()),
                        None
                    );
                    assert_eq!(parent_at_ui_drop.strong_count(), 1, "window model dropped before WindowUi");
                    assert_eq!(child_at_parent_drop.strong_count(), 0);
                    assert!(!process_path.exists());
                    assert_eq!(
                        core.mux_borrow()
                            .screens()
                            .with_pane(last, |_| ()),
                        None
                    );
                    parent_seen.set(true);
                })),
            },
        );
        assert_eq!(install_menu(ui, window, menu), Some(()));
        mux.with_registry_mut(|registry| {
            registry.detach_window_index(window);
            registry
                .window_mut(window)
                .unwrap()
                .mark_destroyed();
            for pane in [first, last] {
                registry.detach_pane_index(pane);
                assert_eq!(registry.unpin_pane(pane), Ok(0));
            }
        });
        super::reclaim_window_storage(server, window);
        assert!(!parent_retired.get());
        super::reclaim_pane(server, first);
        assert!(!parent_retired.get());
        assert!(mux.with_registry(|registry| {
            registry
                .window_storage(window)
                .is_some()
        }));
        super::reclaim_pane(server, last);
        assert!(retired.get());
        assert!(parent_retired.get());
        assert_eq!(pane_lifetime.strong_count(), 0);
        assert_eq!(window_lifetime.strong_count(), 0);
        for pane in [first, last] {
            assert_eq!(ui.with_pane_ui(pane, |_| ()), None);
            assert_eq!(mux.with_pane_process(pane, |_| ()), None);
            assert_eq!(
                mux.screens()
                    .with_pane(pane, |_| ()),
                None
            );
        }
        assert!(mux.with_registry(|registry| {
            registry
                .window_storage(window)
                .is_none()
        }));
    }
}
