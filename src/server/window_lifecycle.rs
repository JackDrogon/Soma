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
    use crate::emulator::screen::Screen;
    use crate::format::test_support::format_tree;
    use crate::format::{FormatFlags, FormatTag, FormatTree};
    use crate::kernel::PaneModeFacts;
    use crate::kernel::model_key::PaneKey;
    use crate::server::ServerBorrow;
    use crate::server::test_support as S;
    use crate::ui::mode::ModeCtx;
    use crate::ui::mode::descriptor::WindowModeDescriptor;
    use crate::ui::mode::descriptor::probe::{ModeFixture, ModeFormatContext};
    use crate::ui::mode::id::ModeId;
    use crate::ui::mode::panes::WindowPanesFlags;
    use crate::ui::test_support as U;

    fn free(context: &mut ModeCtx<'_>, (): ()) {
        let input = context.input();
        assert_eq!(
            input
                .formats()
                .pane_mode_facts(context.pane_key()),
            Some(PaneModeFacts::default())
        );
        context
            .ui()
            .mux()
            .with_registry_mut(|_| ());
    }

    fn formats(context: &ModeFormatContext<'_>, tree: &mut FormatTree) {
        let borrow = tree.borrow();
        assert!(
            borrow
                .pane_mode_facts(context.pane())
                .unwrap()
                .active
        );
        let mux = borrow.mux();
        drop(
            mux.mux()
                .registry()
                .borrow_mut(),
        );
        drop(
            context
                .panes()
                .records()
                .borrow_mut(),
        );
        tree.add(b"mode-port-witness", |value| value.bytes(b"borrow-ended"));
    }

    static MODE: ModeFixture = {
        let mut mode = ModeFixture::new(&MODE, "port-mode", WindowPanesFlags::HIDE_PANE_STATUS, free);
        mode.set_formats(Some(formats));
        mode
    };

    fn insert_mode(server: ServerBorrow<'_>, key: PaneKey, descriptor: &'static WindowModeDescriptor) -> ModeId {
        let instance = U::ui_borrow::new_mode_instance(server.ui());
        let entry = server
            .mux()
            .with_registry(|registry| {
                U::mode_entry::new(
                    registry
                        .pane(key)
                        .unwrap(),
                    None,
                    descriptor,
                    instance,
                )
            });
        server
            .ui()
            .with_pane_ui_mut(key, |ui| U::pane_ui::insert_mode_entry(ui, 0, entry))
            .unwrap()
    }

    #[test]
    fn visible_screen_ports_choose_initialized_mode_then_return_to_base() {
        let fixture = S::ServerFixture::new();
        let server = fixture.borrow();
        let pane = U::pane(server.ui(), Size::default());
        server
            .mux()
            .with_registry_and_screens_mut(|_, screens| {
                screens
                    .get_mut(pane)
                    .unwrap()
                    .base_mut()
                    .set_cursor_x(1)
            });
        assert_eq!(
            server
                .visible_screens()
                .read(pane, Screen::cursor_x),
            Some(1)
        );
        let mut screen = Screen::default();
        screen.set_cursor_x(7);
        crate::ui::mode::test_support::install_mode_screen(server.ui(), pane, screen);
        let pending = insert_mode(server, pane, MODE.descriptor());
        assert!(
            server
                .ui()
                .pane_mode_active(pane)
        );
        assert_eq!(
            server
                .visible_screens()
                .read(pane, Screen::cursor_x),
            Some(7)
        );
        server
            .visible_screens()
            .write(pane, |screen| screen.set_cursor_x(8));
        assert_eq!(
            server
                .visible_screens()
                .read(pane, Screen::cursor_x),
            Some(8)
        );
        server
            .ui()
            .with_pane_ui_mut(pane, |ui| {
                assert_eq!(ui.remove_mode_from_stack(0), pending);
                U::pane_ui::take_mode_entry(ui, pending)
            });
        crate::server::window_lifecycle::free_pane_modes(server, pane);
        assert_eq!(
            server
                .visible_screens()
                .read(pane, Screen::cursor_x),
            Some(1)
        );
    }

    #[test]
    fn mode_defaults_and_free_callbacks_run_after_storage_borrows_end() {
        let fixture = S::ServerFixture::new();
        let pane = U::pane(
            fixture
                .borrow()
                .ui(),
            Size::default(),
        );
        insert_mode(fixture.borrow(), pane, MODE.descriptor());
        let mut tree = FormatTree::new(
            fixture
                .borrow()
                .formats(),
            None,
            None,
            FormatTag::None,
            FormatFlags::empty(),
        );
        format_tree::add_pane_mode_defaults(&mut tree, pane);
        assert_eq!(tree.expand(b"#{mode-port-witness}"), b"borrow-ended");
        crate::server::window_lifecycle::free_pane_modes(fixture.borrow(), pane);
        assert_eq!(
            fixture
                .borrow()
                .formats()
                .pane_mode_facts(pane),
            Some(PaneModeFacts::default())
        );
    }

    mod target_recovery {
        use crate::events::NotificationData;
        use crate::kernel::target::ResolvedTarget;
        use crate::server::test_support as S;

        /// C restores a valid saved target, then pane/link, then session/window, session and default, rejecting a rebound index (events-payload.c:206-268).
        #[test]
        fn target_recovery_prefers_pane_then_saved_link_and_rejects_a_rebound_index() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = S::ServerFixture::new();
            let mux = fixture
                .borrow()
                .mux();
            crate::config::test_support::install_non_command_defaults(mux.globals());
            let saved = mux.with_registry_mut(|registry| {
                crate::mux::test_support::indexed_session(registry, b"saved", 0, 1)
            });
            let recent = mux.with_registry_mut(|registry| {
                crate::mux::test_support::indexed_session(registry, b"recent", 0, 2)
            });
            let saved_link = S::link_window(fixture.borrow(), saved, 3, b"saved-window");
            let other_link = S::link_window(fixture.borrow(), saved, 7, b"other-window");
            let recent_link = S::link_window(fixture.borrow(), recent, 0, b"recent-window");
            let (full, other, fallback) = mux.with_registry(|registry| {
                (
                    registry
                        .targets()
                        .winlink_target(saved_link),
                    registry
                        .targets()
                        .winlink_target(other_link),
                    registry
                        .targets()
                        .winlink_target(recent_link),
                )
            });
            for (stored, expected_link, expected_pane) in [
                (full, saved_link, full.pane),
                (
                    ResolvedTarget {
                        pane: fallback.pane,
                        ..full
                    },
                    recent_link,
                    fallback.pane,
                ),
                (
                    ResolvedTarget {
                        pane: None,
                        ..full
                    },
                    saved_link,
                    full.pane,
                ),
                (
                    ResolvedTarget {
                        winlink: None,
                        pane: None,
                        window: other.window,
                        ..full
                    },
                    other_link,
                    other.pane,
                ),
                (
                    ResolvedTarget {
                        session: Some(saved),
                        ..ResolvedTarget::EMPTY
                    },
                    saved_link,
                    full.pane,
                ),
                (ResolvedTarget::EMPTY, recent_link, fallback.pane),
            ] {
                let mut payload = NotificationData::new();
                payload.set_target_keys(mux, stored);
                let mut restored = ResolvedTarget::ZEROED;
                assert!(crate::events::test_support::notification_data::get_target(
                    &payload,
                    mux,
                    &mut restored
                ));
                assert_eq!((restored.winlink, restored.pane), (Some(expected_link), expected_pane));
            }

            let mut payload = NotificationData::new();
            payload.set_target_keys(mux, full);
            crate::server::window_lifecycle::set_link_window(
                fixture.borrow(),
                saved_link,
                other
                    .window
                    .unwrap(),
            );
            let mut restored = ResolvedTarget::ZEROED;
            assert!(crate::events::test_support::notification_data::get_target(&payload, mux, &mut restored));
            assert_eq!(restored.window, other.window);
            assert_ne!(restored.window, full.window, "a reused index must not restore its old window identity");
            assert_eq!(restored.pane, other.pane);
        }
    }

    mod monitor_registry {
        use std::cell::RefCell;

        use crate::events::monitor::{
            MonitorChange, MonitorNotifyFlags, MonitorRef, MonitorSet, MonitorTargetKind,
        };
        use crate::events::test_support as E;
        use crate::kernel::model_key::{HookMonitorKey, MonitorKey};
        use crate::mux::session::Sessions;
        use crate::server::test_support as S;
        use bstr::BString;

        #[derive(Debug, PartialEq, Eq)]
        struct Report {
            name: Vec<u8>,
            value: Vec<u8>,
            last: Option<Vec<u8>>,
        }

        fn record_report(change: &MonitorChange, reports: &mut Vec<Report>) {
            reports.push(Report {
                name: change
                    .name()
                    .to_vec(),
                value: change
                    .value()
                    .to_vec(),
                last: E::monitor::last(change).map(|last| last.to_vec()),
            });
        }

        /// One registered monitor set and the role that owns it.
        ///
        /// The runtime is declared last so it outlives the deadlines the set arms, and
        /// every operation that can arm one runs inside it.
        struct MonitorFixture {
            core: S::ServerFixture,
            reports: RefCell<Vec<Report>>,
            key: MonitorKey,
            destroyed: bool,
            runtime: tokio::runtime::Runtime,
        }

        impl MonitorFixture {
            fn new() -> Self {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_time()
                    .build()
                    .expect("monitor fixture runtime");
                let core = S::ServerFixture::new();
                let reports = RefCell::new(Vec::new());
                let key = E::monitor::for_session(
                    Sessions::new(
                        core.borrow()
                            .mux(),
                    ),
                    core.borrow()
                        .events()
                        .monitors()
                        .monitors(),
                    core.borrow()
                        .mux()
                        .deadlines(),
                    None,
                    HookMonitorKey::from_parts(1, 1).unwrap(),
                );
                Self {
                    core,
                    reports,
                    key,
                    destroyed: false,
                    runtime,
                }
            }

            /// The set the fixture's key names, with the state kept private in the monitor module.
            fn with<R>(&self, read: impl FnOnce(&mut MonitorSet) -> R) -> R {
                E::monitor::with(
                    MonitorRef::new(
                        self.core
                            .borrow()
                            .events()
                            .monitors(),
                        self.key,
                    ),
                    read,
                )
                .expect("the fixture's monitor is still registered")
            }
        }

        impl Drop for MonitorFixture {
            fn drop(&mut self) {
                if !self.destroyed {
                    MonitorRef::new(
                        self.core
                            .borrow()
                            .events()
                            .monitors(),
                        self.key,
                    )
                    .remove();
                }
            }
        }

        /// C monitor.c:438,468 reports per target; Rust rechecks the link and formats after each report.
        #[test]
        fn all_window_reports_recheck_a_rebound_link_before_the_next_subscription() {
            let fixture = MonitorFixture::new();
            let mux = fixture
                .core
                .borrow()
                .mux();
            let _entered = fixture
                .runtime
                .enter();
            let session = mux
                .with_registry_mut(|models| crate::mux::test_support::indexed_session(models, b"session", 0, 0));
            let link = S::link_window(
                fixture
                    .core
                    .borrow(),
                session,
                0,
                b"original",
            );
            let replacement = S::window(
                fixture
                    .core
                    .borrow(),
                crate::kernel::geometry::Size {
                    width: 80,
                    height: 24,
                },
            );
            mux.with_registry_mut(|models| {
                models
                    .window_mut(replacement)
                    .unwrap()
                    .rename(BString::from(b"replacement"));
            });
            let monitor = MonitorRef::new(
                fixture
                    .core
                    .borrow()
                    .events()
                    .monitors(),
                fixture.key,
            );
            for name in [b"a", b"z"] {
                monitor.subscribe(
                    name,
                    MonitorTargetKind::MONITOR_ALL_WINDOWS,
                    -1,
                    b"#{window_name}",
                    MonitorNotifyFlags::INITIAL,
                );
            }
            let now = fixture
                .core
                .borrow()
                .events()
                .turn_clock()
                .now();
            let mut scan = monitor.reports(now);
            let change = scan
                .next()
                .expect("first subscription reports");
            record_report(
                &change,
                &mut fixture
                    .reports
                    .borrow_mut(),
            );
            assert_eq!(change.name(), b"a");
            crate::server::window_lifecycle::set_link_window(
                fixture
                    .core
                    .borrow(),
                link,
                replacement,
            );
            let change = scan
                .next()
                .expect("next subscription sees the rebound link");
            record_report(
                &change,
                &mut fixture
                    .reports
                    .borrow_mut(),
            );
            assert!(
                scan.next()
                    .is_none()
            );

            assert_eq!(
                *fixture
                    .reports
                    .borrow(),
                [
                    Report {
                        name: b"a".to_vec(),
                        value: b"original".to_vec(),
                        last: None
                    },
                    Report {
                        name: b"z".to_vec(),
                        value: b"replacement".to_vec(),
                        last: None
                    },
                ]
            );
            let replacement_id = mux.with_registry(|models| {
                models
                    .window(replacement)
                    .unwrap()
                    .id()
                    .get()
            });
            fixture.with(|set| {
                let history = E::monitor::window_history(set, b"z").unwrap();
                assert_eq!(history.len(), 1);
                assert!(history[0] == (replacement_id, 0));
            });
        }
    }

    use super::{release_window, remove_link, set_link_window};
    use crate::events::Events;
    use crate::kernel::border::BoxLines;
    use crate::kernel::geometry::{Point, Size};
    use crate::language::CmdList;
    use crate::mux::test_support::{model_registry, window, window_registry_mut};
    use crate::mux::window::{PaneFlags, WindowFlags};
    use crate::process::EditorFile;
    use crate::server::test_support::{RegisteredSession, probe};
    use crate::ui::overlay::menu::{Menu, MenuDisplayOptions, MenuFlags, install_menu, prepare_window_menu};
    use crate::ui::prompt::options::PromptOptions;
    use crate::ui::prompt::{Prompt, PromptKind};
    use bstr::BString;
    use std::cell::Cell;
    use std::os::unix::ffi::OsStrExt;
    use std::rc::Rc;

    /// Retained children gate parent reclamation; UI teardown precedes process/model destruction.
    #[test]
    fn reclaim_retires_ui_before_process_and_model_and_waits_for_last_pane() {
        let fixture = Rc::new(S::ServerFixture::new());
        crate::config::test_support::install_non_command_defaults(
            fixture
                .borrow()
                .mux()
                .globals(),
        );
        let server = fixture.borrow();
        let window = super::create_window(server, 80, 24, 0, 0);
        let first = crate::server::pane_create::add_pane(server, window, None, 0, Default::default());
        let last = crate::server::pane_create::add_pane(server, window, Some(first), 0, Default::default());
        let mux = fixture
            .borrow()
            .mux();
        let pane_commands = Rc::new(CmdList::new(
            fixture
                .borrow()
                .clients()
                .queue()
                .list_groups(),
            mux.widths(),
        ));
        let pane_lifetime = Rc::downgrade(&pane_commands);
        let window_commands = Rc::new(CmdList::new(
            fixture
                .borrow()
                .clients()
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
        let root = soma_test_harness::new_run_root("reclaim-order");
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
        let cleanup = Rc::downgrade(&fixture);
        let process_path = path.clone();
        let pane_at_ui_drop = pane_lifetime.clone();
        let callbacks = U::prompt_release_witness(move || {
            let core = cleanup
                .upgrade()
                .unwrap();
            assert_eq!(
                core.borrow()
                    .ui()
                    .with_pane_ui(last, |_| ()),
                None
            );
            assert!(process_path.exists(), "process was dropped before PaneUi");
            assert_eq!(pane_at_ui_drop.strong_count(), 1, "model was dropped before PaneUi");
            seen.set(true);
        });
        let ui = fixture
            .borrow()
            .ui();
        let prompt = Prompt::new(
            ui.prompt(),
            PromptOptions {
                continuation: Some(callbacks),
                ..Default::default()
            },
        );
        ui.with_pane_ui_mut(last, |ui| {
            U::pane_ui::install_prompt(ui, prompt, Rc::new(U::pane_prompt::new(None, PromptKind::default())))
        });
        let parent_retired = Rc::new(Cell::new(false));
        let parent_seen = Rc::clone(&parent_retired);
        let cleanup = Rc::downgrade(&fixture);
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
                callback: Some(crate::server::test_support::menu_probe::completion(move |_, _, _| {
                    let core = cleanup
                        .upgrade()
                        .unwrap();
                    assert_eq!(
                        core.borrow()
                            .ui()
                            .with_window_ui(window, |_| ()),
                        None
                    );
                    assert_eq!(parent_at_ui_drop.strong_count(), 1, "window model dropped before WindowUi");
                    assert_eq!(child_at_parent_drop.strong_count(), 0);
                    assert!(!process_path.exists());
                    assert_eq!(
                        core.borrow()
                            .mux()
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
            model_registry::detach_window_index(registry, window);
            registry
                .window_mut(window)
                .unwrap()
                .mark_destroyed();
            for pane in [first, last] {
                model_registry::detach_pane_index(registry, pane);
                assert_eq!(model_registry::unpin_pane(registry, pane), Ok(0));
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

    #[test]
    fn detached_current_link_remains_addressable_until_session_teardown() {
        let fixture = RegisteredSession::new(0);
        let server = fixture
            .fixture()
            .borrow();
        let mux = server.mux();
        let link_key = mux.with_registry_mut(|registry| {
            let key = registry
                .winlinks_mut()
                .add_winlink(fixture.key(), 0)
                .unwrap();
            registry
                .session_mut(fixture.key())
                .unwrap()
                .set_current_key(Some(key));
            key
        });
        crate::server::window_lifecycle::remove_link(server, link_key, None);
        mux.with_registry(|registry| {
            let session = registry
                .session(fixture.key())
                .unwrap();
            let current = registry
                .winlink(
                    session
                        .current_key()
                        .unwrap(),
                )
                .unwrap();
            assert!(
                session
                    .windows()
                    .is_empty()
            );
            assert_eq!(session.current_key(), Some(link_key));
            assert_eq!(current.index(), 0);
            assert_eq!(current.key(), Some(link_key));
        });
        let owner = mux.with_registry_mut(|registry| {
            registry
                .session_mut(fixture.key())
                .unwrap()
                .assign_current(None);
            registry.remove_winlink(link_key)
        });
        assert!(owner.is_some(), "deferred winlink owner disappeared");
        mux.with_registry(|registry| {
            let session = registry
                .session(fixture.key())
                .unwrap();
            assert!(
                session
                    .current_key()
                    .is_none()
            );
            assert!(
                registry
                    .winlink(link_key)
                    .is_none(),
                "teardown releases detached link storage"
            );
        });
    }

    #[test]
    fn destroying_a_zoomed_window_discards_snapshots_without_restoring_pane_geometry() {
        let fixture = S::ServerFixture::new();
        let (window, left, right) = S::split_window(fixture.borrow(), 81, 24);
        assert!(crate::server::window_zoom::zoom(fixture.borrow(), left));
        let changes = std::rc::Rc::new(std::cell::Cell::new(0));
        let observed = std::rc::Rc::clone(&changes);
        Events::new(
            fixture
                .borrow()
                .events()
                .dispatch(),
        )
        .add_sink(b"window-layout-changed", probe::sink(move |_| observed.set(observed.get() + 1)));

        release_window(fixture.borrow(), window, b"zoom teardown");

        assert_eq!(changes.get(), 0);
        fixture
            .borrow()
            .mux()
            .with_registry(|registry| {
                let owner = registry
                    .window_storage(window)
                    .unwrap();
                assert!(owner.destroyed());
                assert!(
                    !owner
                        .flags()
                        .contains(WindowFlags::ZOOMED)
                );
                assert_eq!(owner.layout_root(), None);
                assert_eq!(owner.saved_layout_root(), None);
                for (key, width) in [(left, 81), (right, 40)] {
                    let pane = registry
                        .pane(key)
                        .unwrap();
                    assert_eq!(
                        pane.size()
                            .width,
                        width
                    );
                    assert_eq!(pane.layout_cell(), None);
                    assert_eq!(pane.saved_layout_cell(), None);
                    assert!(
                        !pane
                            .flags()
                            .contains(PaneFlags::ZOOMED)
                    );
                    assert!(
                        pane.flags()
                            .contains(PaneFlags::DESTROYED)
                    );
                }
            });
    }

    mod teardown_order {
        use super::*;
        use crate::emulator::input::{InputOwner, InputParserHandle};
        use crate::emulator::screen::Screen;
        use std::cell::RefCell;

        /// Given retained pane storage with live screens, when reclaim sees pins then zero pins,
        /// then the first call is untouched and the final owner drops before its destroyed parent is reclaimed.
        #[test]
        fn final_reclaim_preserves_pinned_storage_and_frees_screens_before_owner_and_parent() {
            // Given
            let fixture = Rc::new(S::ServerFixture::new());
            let mux = fixture
                .borrow()
                .mux();
            let ui = fixture
                .borrow()
                .ui();
            crate::config::test_support::install_non_command_defaults(
                fixture
                    .borrow()
                    .mux()
                    .globals(),
            );
            let key = U::pane(
                fixture
                    .borrow()
                    .ui(),
                Size::default(),
            );
            let parser = fixture
                .borrow()
                .with_input(None, |input| InputParserHandle::new(input, InputOwner::Pane(key)));
            let input = parser.owner();
            let characters_before = Rc::strong_count(
                fixture
                    .borrow()
                    .formats()
                    .characters(),
            );
            let mut base = Screen::default();
            let mut status = Screen::default();
            base.init(ui.screen_resources(), 2, 2, 0);
            status.init(ui.screen_resources(), 2, 1, 0);
            ui.with_pane_ui_mut(key, |ui| {
                ui.border_status_line_mut()
                    .cache_expanded(Some(BString::from("border")));
            });
            let window = mux.with_registry_and_screens_mut(|registry, screens| {
                let pane = registry
                    .pane_mut(key)
                    .unwrap();
                let screen = screens
                    .get_mut(key)
                    .unwrap();
                assert!(
                    screen
                        .install_input_parser(parser)
                        .is_none()
                );
                *screen.base_mut() = base;
                *screen.status_screen_mut() = status;
                let parent = pane
                    .window_key()
                    .unwrap();
                model_registry::detach_pane_index(registry, key);
                model_registry::detach_window_index(registry, parent);
                registry
                    .window_mut(parent)
                    .unwrap()
                    .mark_destroyed();
                parent
            });
            assert_eq!(
                Rc::strong_count(
                    fixture
                        .borrow()
                        .formats()
                        .characters()
                ),
                characters_before + 2
            );
            let log: Rc<RefCell<Vec<&'static str>>> = Rc::new(RefCell::new(Vec::new()));
            let callback_log = Rc::clone(&log);
            let cleanup = Rc::downgrade(&fixture);
            // A residual prompt is only an owner-drop witness, not the semantic destroy fixture: its bare
            // drop runs no `on_free`, so the observation rides on its input capture.
            let witness = U::prompt_release_witness(move || {
                let core = cleanup
                    .upgrade()
                    .unwrap();
                core.borrow()
                    .mux()
                    .with_registry(|registry| {
                        assert!(
                            registry
                                .pane(key)
                                .is_none()
                        );
                        assert!(
                            registry
                                .window_storage(window)
                                .is_some()
                        );
                    });
                assert_eq!(
                    Rc::strong_count(
                        core.borrow()
                            .formats()
                            .characters()
                    ),
                    characters_before
                );
                assert_eq!(
                    core.borrow()
                        .ui()
                        .with_pane_ui(key, |_| ()),
                    None
                );
                assert_eq!(S::registered_parser_count(core.borrow()), 1);
                callback_log
                    .borrow_mut()
                    .extend([
                        "owner removed at drop",
                        "both screens freed at drop",
                        "owner prompt capture released while parent retained",
                    ]);
            });
            U::install_prompt_callbacks(
                fixture
                    .borrow()
                    .ui(),
                key,
                witness,
            );

            // When / Then
            crate::server::window_lifecycle::reclaim_pane(fixture.borrow(), key);
            assert_eq!(S::registered_parser_count(fixture.borrow()), 1);
            assert_eq!(
                ui.emulator()
                    .with_input_parser(input, |_| ()),
                Some(())
            );
            assert_eq!(ui.with_pane_ui(key, |ui| ui.has_prompt()), Some(true));
            ui.with_pane_ui_mut(key, |ui| {
                assert_eq!(
                    ui.border_status_line_mut()
                        .expanded(),
                    Some(&BString::from("border"))
                );
            });
            mux.with_registry_and_screens_mut(|registry, screens| {
                let pane = screens
                    .get_mut(key)
                    .unwrap();
                assert_eq!(
                    pane.base()
                        .grid()
                        .height(),
                    2
                );
                assert_eq!(
                    pane.status_screen()
                        .grid()
                        .height(),
                    1
                );
                assert_eq!(model_registry::unpin_pane(registry, key), Ok(0));
            });
            assert!(
                log.borrow()
                    .is_empty()
            );
            log.borrow_mut()
                .push("nonzero pins leave storage untouched");
            crate::server::window_lifecycle::reclaim_pane(fixture.borrow(), key);
            assert_eq!(S::registered_parser_count(fixture.borrow()), 0);
            assert_eq!(
                ui.emulator()
                    .with_input_parser(input, |_| ()),
                None
            );
            assert_eq!(ui.with_pane_ui(key, |_| ()), None);
            assert_eq!(mux.with_pane_process(key, |_| ()), None);
            assert_eq!(
                mux.screens()
                    .with_pane(key, |_| ()),
                None
            );
            assert!(mux.with_registry(|registry| {
                registry
                    .window_storage(window)
                    .is_none()
            }));
            log.borrow_mut()
                .push("destroyed parent reclaimed");
            assert_eq!(
                *log.borrow(),
                [
                    "nonzero pins leave storage untouched",
                    "owner removed at drop",
                    "both screens freed at drop",
                    "owner prompt capture released while parent retained",
                    "destroyed parent reclaimed"
                ]
            );
        }
    }

    mod lifecycle {
        use super::*;
        use crate::mux::test_support::window_empty;
        use crate::mux::window::Windows;

        /// Production creation registers spawn identity, detach retains it, and final reclamation takes it.
        #[test]
        fn process_companion_lives_until_final_pane_reclaim() {
            let fixture = S::ServerFixture::new();
            let mux = fixture
                .borrow()
                .mux();
            let (_, key, _) = S::split_window(fixture.borrow(), 80, 24);
            assert_eq!(
                mux.with_pane_process(key, |record| record
                    .process()
                    .pid()),
                Some(0)
            );
            mux.with_pane_process_mut(key, |record| {
                record
                    .process_mut()
                    .set_pid(42)
            })
            .unwrap();
            mux.with_registry_mut(|registry| {
                model_registry::detach_pane_index(registry, key);
                assert_eq!(model_registry::pane_pins(registry, key), Some(1));
            });
            crate::server::window_lifecycle::reclaim_pane(fixture.borrow(), key);
            assert_eq!(
                mux.with_pane_process(key, |record| record
                    .process()
                    .pid()),
                Some(42)
            );
            mux.with_registry_mut(|registry| {
                assert_eq!(model_registry::unpin_pane(registry, key), Ok(0));
            });
            crate::server::window_lifecycle::reclaim_pane(fixture.borrow(), key);
            assert_eq!(
                mux.with_pane_process(key, |record| record
                    .process()
                    .pid()),
                None
            );
            assert!(mux.with_registry(|registry| {
                registry
                    .pane(key)
                    .is_none()
            }));
        }

        mod orchestration {
            use super::*;

            /// Given a retained window, when a temporary pin is released, then its original ownership remains.
            #[test]
            fn temporary_pins_balance_without_destroying_the_window() {
                // Given
                let fixture = S::ServerFixture::new();
                let mux = fixture
                    .borrow()
                    .mux();
                let key = mux.with_registry_mut(|registry| {
                    let key =
                        window_registry_mut::create_window(&mut registry.window_registry_mut(), window_empty());
                    model_registry::pin_window(registry, key).unwrap();
                    key
                });

                // When
                Windows::new(mux).retain_window(key, b"temporary");
                release_window(fixture.borrow(), key, b"temporary");

                // Then
                mux.with_registry(|registry| {
                    assert_eq!(
                        crate::mux::test_support::window_registry::window_references(
                            &model_registry::window_registry(registry),
                            key
                        ),
                        1,
                        "original pin remains"
                    );
                    assert!(
                        registry
                            .window(key)
                            .is_some(),
                        "window is still registered"
                    );
                });
            }
        }
    }

    mod teardown {
        use super::*;
        use crate::ui::prompt::{PromptContinuation, continuation::probe::PromptProbe};

        /// Given a pane prompt, when destroyed, then cleanup can re-enter after the destroyed flag commits.
        #[test]
        fn prompt_cleanup_observes_destroyed_storage_and_no_public_identity() {
            // Given
            let fixture = Rc::new(S::ServerFixture::new());
            let pane = U::pane(
                fixture
                    .borrow()
                    .ui(),
                Size::default(),
            );
            let cleaned = Rc::new(std::cell::Cell::new(false));
            let seen = Rc::clone(&cleaned);
            let cleanup = Rc::downgrade(&fixture);
            let prompt = Prompt::new(
                fixture
                    .borrow()
                    .ui()
                    .prompt(),
                PromptOptions {
                    continuation: Some(PromptContinuation::Probe(PromptProbe::new(
                        (),
                        Some(Box::new(move || {
                            let core = cleanup
                                .upgrade()
                                .unwrap();
                            assert_eq!(
                                core.borrow()
                                    .ui()
                                    .with_pane_ui(pane, |ui| ui.has_prompt()),
                                Some(false),
                                "prompt ownership is released before cleanup"
                            );
                            core.borrow()
                                .mux()
                                .with_registry(|registry| {
                                    let owner = registry
                                        .pane(pane)
                                        .unwrap();
                                    assert!(
                                        owner
                                            .flags()
                                            .contains(PaneFlags::DESTROYED),
                                        "destroyed flag precedes cleanup"
                                    );
                                    assert_eq!(
                                        registry.pane_key_by_id(owner.id()),
                                        None,
                                        "identity detaches before cleanup"
                                    );
                                });
                            seen.set(true);
                        })),
                    ))),
                    ..Default::default()
                },
            );
            fixture
                .borrow()
                .ui()
                .with_pane_ui_mut(pane, |ui| {
                    let data = Rc::new(U::pane_prompt::new(None, PromptKind::PROMPT_TYPE_INVALID));
                    U::pane_ui::install_prompt(ui, prompt, data)
                });

            // When
            crate::server::window_lifecycle::destroy_pane(fixture.borrow(), pane);

            // Then
            assert!(cleaned.get(), "cleanup must run once during teardown");
            assert_eq!(
                fixture
                    .borrow()
                    .mux()
                    .with_registry(|registry| model_registry::pane_pins(registry, pane)),
                Some(1),
                "the close barrier retains storage"
            );
            assert!(
                fixture
                    .borrow()
                    .mux()
                    .with_registry(|registry| crate::mux::test_support::pane::pending_lifecycle(
                        registry
                            .pane(pane)
                            .unwrap()
                    )
                    .is_some()),
                "reclaim waits for lifecycle dispatch"
            );
        }
    }

    mod creation {
        use super::*;
        use crate::mux::window::{ScrollbarMode, ScrollbarPosition};

        /// Given inherited window options, when created, then identity, geometry and timers are initialized.
        #[test]
        fn creation_initializes_owned_state_and_registration() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = S::ServerFixture::new();
            let mux = fixture
                .borrow()
                .mux();
            let globals = mux.globals();
            for name in [
                b"pane-scrollbars".as_slice(),
                b"pane-scrollbars-position",
                b"monitor-silence",
                b"monitor-activity",
            ] {
                globals
                    .global_window_options()
                    .borrow_mut()
                    .set_default(crate::config::options::OptionDef::find(name).unwrap(), None);
            }
            let expected_scrollbar = (ScrollbarMode::Off, ScrollbarPosition::Right);
            globals
                .global_window_options()
                .borrow_mut()
                .set_number(b"monitor-activity", 1);

            // When
            let first = crate::server::window_lifecycle::create_window(fixture.borrow(), 81, 25, 0, 7);
            let second = crate::server::window_lifecycle::create_window(fixture.borrow(), 40, 12, 9, 0);

            // Then
            for key in [first, second] {
                assert_eq!(
                    fixture
                        .borrow()
                        .ui()
                        .with_window_ui(key, |_| ()),
                    Some(())
                );
                assert!(mux.with_registry(|registry| {
                    window::alerts_queued(
                        registry
                            .window(key)
                            .unwrap(),
                    )
                }));
            }
            mux.with_registry(|registry| {
                let window = registry
                    .window(first)
                    .unwrap();
                assert_eq!(window.key(), Some(first), "registered key");
                assert_eq!(registry.window_key_by_id(window.id()), Some(first), "public index");
                assert_eq!(
                    window.size(),
                    Size {
                        width: 81,
                        height: 25
                    },
                    "cell dimensions"
                );
                assert_eq!(window.manual_size(), window.size(), "manual dimensions start at cell size");
                assert_eq!(
                    window.pixels(),
                    Size {
                        width: 16,
                        height: 7
                    },
                    "defaults apply per axis"
                );
                assert_eq!(window.scrollbar(), expected_scrollbar, "inherited scrollbar options");
                assert_eq!(window.last_layout(), None, "no previous layout");
                assert!(window::silence_deadline_order(window).is_some(), "silence timer order");
                assert!(window::name_deadline_order(window).is_some(), "name timer order");
                assert!(
                    window
                        .offset_deadline_order()
                        .is_some(),
                    "offset timer order"
                );
                assert!(window::creation_time(window).as_second() > 0, "creation timestamp");
                assert!(
                    window
                        .activity_time()
                        .as_second()
                        > 0,
                    "activity timestamp"
                );
                let other = registry
                    .window(second)
                    .unwrap();
                assert_ne!(window.id(), other.id(), "distinct public IDs");
                assert_eq!(
                    other.pixels(),
                    Size {
                        width: 9,
                        height: 32
                    },
                    "vertical default"
                );
            });
        }
    }

    mod menu_lifecycle {
        use super::*;
        use crate::kernel::key::Key;
        use crate::mux::window::Windows;
        use std::cell::RefCell;

        #[test]
        fn destroying_a_window_cancels_its_menu_after_layout_clear_and_before_pane_teardown() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = Rc::new(S::ServerFixture::new());
            let (window, pane) = S::window_with_pane(fixture.borrow());
            Windows::new(
                fixture
                    .borrow()
                    .mux(),
            )
            .retain_window(window, b"menu lifecycle");
            let log = Rc::new(RefCell::new(Vec::new()));
            let notification_log = Rc::clone(&log);
            Events::new(
                fixture
                    .borrow()
                    .events()
                    .dispatch(),
            )
            .add_sink(
                b"window-closed",
                probe::sink(move |context| {
                    let mux = context
                        .server()
                        .mux();
                    mux.with_registry(|registry| {
                        let window_state = registry
                            .window_storage(window)
                            .unwrap();
                        assert_eq!(registry.window_key_by_id(window_state.id()), Some(window));
                        assert!(
                            window_state
                                .layout_root()
                                .is_some()
                        );
                        assert!(!window_state.destroyed());
                        let pane_state = registry
                            .pane(pane)
                            .unwrap();
                        assert!(
                            pane_state
                                .layout_cell()
                                .is_some()
                        );
                        assert!(
                            !pane_state
                                .flags()
                                .contains(PaneFlags::DESTROYED)
                        );
                    });
                    notification_log
                        .borrow_mut()
                        .push("window-closed");
                }),
            );
            let prompt_log = Rc::clone(&log);
            let prompt_root = Rc::downgrade(&fixture);
            let prompt_alive = U::install_prompt_witness(
                fixture
                    .borrow()
                    .ui(),
                pane,
                move || {
                    let core = prompt_root
                        .upgrade()
                        .unwrap();
                    core.borrow()
                        .mux()
                        .with_registry(|registry| {
                            let pane_state = registry
                                .pane(pane)
                                .unwrap();
                            assert!(
                                pane_state
                                    .flags()
                                    .contains(PaneFlags::DESTROYED)
                            );
                            let window_state = registry
                                .window_storage(window)
                                .unwrap();
                            assert!(
                                !window_state
                                    .panes()
                                    .contains(&pane)
                            );
                            assert!(!window_state.destroyed());
                        });
                    prompt_log
                        .borrow_mut()
                        .push("pane-prompt-free");
                },
            );
            let cancel_log = Rc::clone(&log);
            let cancel_root = Rc::downgrade(&fixture);
            S::install_menu(
                fixture.borrow(),
                window,
                Box::new(move |supplied_server, index, key| {
                    assert!(supplied_server.is_none());
                    assert_eq!((index, key), (u32::MAX, Key::NONE));
                    let core = cancel_root
                        .upgrade()
                        .unwrap();
                    assert_eq!(
                        core.borrow()
                            .ui()
                            .with_pane_ui(pane, |ui| ui.has_prompt()),
                        Some(true)
                    );
                    core.borrow()
                        .mux()
                        .with_registry(|registry| {
                            let window_state = registry
                                .window_storage(window)
                                .unwrap();
                            assert_eq!(registry.window_key_by_id(window_state.id()), None);
                            assert_eq!(window_state.layout_root(), None);
                            assert_eq!(window_state.saved_layout_root(), None);
                            assert!(!window_state.destroyed());
                            assert!(
                                window_state
                                    .panes()
                                    .contains(&pane)
                            );
                            let pane_state = registry
                                .pane(pane)
                                .unwrap();
                            assert_eq!(pane_state.layout_cell(), None);
                            assert!(
                                !pane_state
                                    .flags()
                                    .contains(PaneFlags::DESTROYED)
                            );
                        });
                    assert!(
                        prompt_alive
                            .upgrade()
                            .is_some()
                    );
                    cancel_log
                        .borrow_mut()
                        .push("menu-cancel");
                }),
            );

            release_window(fixture.borrow(), window, b"menu lifecycle");

            assert_eq!(*log.borrow(), ["window-closed", "menu-cancel", "pane-prompt-free"]);
            assert_eq!(
                fixture
                    .borrow()
                    .ui()
                    .with_pane_ui(pane, |ui| ui.has_prompt()),
                Some(false)
            );
            fixture
                .borrow()
                .mux()
                .with_registry(|registry| {
                    let window_state = registry
                        .window_storage(window)
                        .unwrap();
                    assert!(window_state.destroyed());
                    assert_eq!(registry.window_key_by_id(window_state.id()), None);
                    let pane_state = registry
                        .pane(pane)
                        .unwrap();
                    assert!(
                        pane_state
                            .flags()
                            .contains(PaneFlags::DESTROYED)
                    );
                });
            drop(fixture);
            assert_eq!(*log.borrow(), ["window-closed", "menu-cancel", "pane-prompt-free"]);
        }
    }

    mod links {
        use super::*;
        use crate::mux::window::WinLinkMap;

        /// Given pinned windows, when a link is attached twice, rebound and removed, then ownership balances.
        #[test]
        fn rebinding_and_removing_preserve_pins_and_reverse_links() {
            // Given
            let fixture = S::ServerFixture::new();
            let mux = fixture
                .borrow()
                .mux();
            let session = crate::mux::test_support::register_session(mux, 0, b"rebind", 0);
            let (first, link) = crate::mux::test_support::window_and_link(
                fixture
                    .borrow()
                    .mux(),
                session,
                0,
            );
            let (second, _) = crate::mux::test_support::window_and_link(
                fixture
                    .borrow()
                    .mux(),
                session,
                1,
            );

            // When
            set_link_window(fixture.borrow(), link, first);
            set_link_window(fixture.borrow(), link, first);
            mux.with_registry(|registry| {
                assert_eq!(
                    registry
                        .window_usage(first)
                        .unwrap()
                        .links,
                    1,
                    "same-window attach is a no-op"
                );
                assert_eq!(
                    registry
                        .window(first)
                        .unwrap()
                        .winlinks(),
                    &[link]
                );
            });
            set_link_window(fixture.borrow(), link, second);

            // Then
            mux.with_registry(|registry| {
                assert_eq!(
                    registry
                        .window_usage(first)
                        .unwrap()
                        .links,
                    0
                );
                assert_eq!(
                    registry
                        .window_usage(first)
                        .unwrap()
                        .pins,
                    1
                );
                let first_window = registry
                    .window(first)
                    .unwrap();
                assert!(
                    first_window
                        .winlinks()
                        .is_empty()
                );
                assert_eq!(
                    registry
                        .window(second)
                        .unwrap()
                        .winlinks(),
                    &[link]
                );
                assert_eq!(
                    registry
                        .winlink(link)
                        .unwrap()
                        .window_key(),
                    Some(second)
                );
            });

            // When / Then
            remove_link(fixture.borrow(), link, None);
            mux.with_registry(|registry| {
                assert_eq!(
                    registry
                        .session(session)
                        .unwrap()
                        .winlink_at_index(0),
                    None
                );
                assert_eq!(
                    registry
                        .window_usage(second)
                        .unwrap()
                        .links,
                    0
                );
                assert_eq!(
                    registry
                        .window_usage(second)
                        .unwrap()
                        .pins,
                    1
                );
                let second_window = registry
                    .window(second)
                    .unwrap();
                assert!(
                    second_window
                        .winlinks()
                        .is_empty()
                );
            });
        }

        /// Given a detached map, when its link is removed, then only that map loses the index.
        #[test]
        fn detached_removal_leaves_the_session_map_untouched() {
            // Given
            let fixture = S::ServerFixture::new();
            let session = crate::mux::test_support::register_session(
                fixture
                    .borrow()
                    .mux(),
                0,
                b"detached",
                0,
            );
            let (window, link) = crate::mux::test_support::window_and_link(
                fixture
                    .borrow()
                    .mux(),
                session,
                3,
            );
            set_link_window(fixture.borrow(), link, window);
            let mut detached = WinLinkMap::from([(3, link)]);

            // When
            remove_link(fixture.borrow(), link, Some(&mut detached));

            // Then
            assert!(detached.is_empty());
            fixture
                .borrow()
                .mux()
                .with_registry(|registry| {
                    assert_eq!(
                        registry
                            .session(session)
                            .unwrap()
                            .winlink_at_index(3),
                        Some(link)
                    );
                    assert_eq!(
                        registry
                            .window_usage(window)
                            .unwrap()
                            .links,
                        0
                    );
                    assert_eq!(
                        registry
                            .window_usage(window)
                            .unwrap()
                            .pins,
                        1
                    );
                });
        }
    }
}
