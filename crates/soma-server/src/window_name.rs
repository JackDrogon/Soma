use jiff::Timestamp;
use soma_config::options::option_owner::OptionOwner;
use soma_events::payload::window_notifications::prepare_window_renamed;
use soma_format::format_tree::{FormatFlags, FormatTree};
use soma_format::jobs::cache_identity::FormatTag;
use soma_kernel::model_key::WindowKey;
use soma_kernel::target::ResolvedTarget;
use soma_mux::target_navigator::SessionChoice;
use soma_mux::window::windows::Windows;
use soma_platform::text_diagnostics;
use soma_text::c_string;

use super::server_borrow::ServerBorrow;
use crate::event_dispatch;
use crate::server_actions::ServerActions;

/// Cleans and commits the name before publishing the previous and current name bytes.
/// Port of `window_set_name()`; rejected names leave the window unchanged, and input ends at the first NUL.
pub fn set_window_name(server: ServerBorrow<'_>, window: WindowKey, new_name: &[u8], untrusted: bool) {
    let mux = server.mux();
    // Step 1: apply the existing name policy before changing model state.
    let Some(name) = text_diagnostics::clean_name(mux.widths(), c_string::c_string_bytes(new_name), untrusted)
    else {
        return;
    };
    let previous_name = Windows::new(mux).commit_name(window, name);
    // Step 2: sample the committed target, then notify outside the model borrow.
    let target = mux
        .with_registry(|registry| {
            registry
                .targets()
                .window_target(window, SessionChoice::MostRecent)
        })
        .unwrap_or(ResolvedTarget::EMPTY);
    event_dispatch::fire(server, prepare_window_renamed(mux, window, target, &previous_name));
}

/// Debounces automatic naming before expanding the format and publishing a changed name.
/// Port of `check_window_name()` and `format_window_name()` in `names.c`; requires a live window.
/// Model steps release their borrows before format callbacks, rename notifications and redraw requests.
pub(crate) fn check_name(server: ServerBorrow<'_>, key: WindowKey) {
    let input = server.mux();
    let formats = server.formats();
    // Step 1: require a changed active pane with automatic naming enabled.
    let Some((id, active, changed)) = Windows::name_check_snapshot(input, key) else {
        return;
    };
    let owner = OptionOwner::Window(key);
    if formats
        .options(owner)
        .number(b"automatic-rename")
        == 0
    {
        return;
    }
    if !changed {
        soma_platform::log_debug!("@{} active pane not changed", id.get());
        return;
    }
    soma_platform::log_debug!("@{} active pane changed", id.get());

    // Step 2: debounce once, or commit the due check before format callbacks can re-enter.
    let now = Timestamp::now();
    let time_left = Windows::name_time_remaining(input, key, now);
    if time_left != 0 {
        Windows::defer_name_check(input, key, id, time_left);
        return;
    }
    Windows::commit_name_check(input, key, active, now);

    // Step 3: expand outside model borrows and redraw only when the name changes.
    let mut format = FormatTree::new(formats, None, None, FormatTag::Window(id), FormatFlags::empty());
    format.add_window_pane_defaults(key);
    let template = formats
        .options(owner)
        .string(b"automatic-rename-format");
    let new_name = format.expand(&template);
    drop(format);
    if !Windows::name_has_changed(input, key, id, &new_name) {
        return;
    }
    set_window_name(server, key, &new_name, true);
    let actions = ServerActions::new(server);
    actions.redraw_window_borders(key);
    actions.status_window(key);
}

#[cfg(test)]
mod tests {
    use soma_deadline::deadline_kind::DeadlineKind;
    use soma_deadline::deadline_owner::DeadlineOwner;
    use soma_mux::window::flags::PaneFlags;
    use soma_mux::window::windows::Windows;

    use super::*;
    use crate::test_fixtures as S;

    mod lifecycle {
        mod orchestration {
            use soma_kernel::geometry::Size;
            use soma_mux::window::windows::Windows;

            use crate::test_fixtures as S;
            use crate::window_name::set_window_name;

            /// Given a registered window, when renamed with a C-string suffix, then only bytes before NUL survive.
            #[test]
            fn renaming_truncates_at_the_c_string_boundary() {
                // Given
                let fixture = S::ServerFixture::new();
                let key = S::window(fixture.borrow(), Size::default());
                Windows::new(
                    fixture
                        .borrow()
                        .mux(),
                )
                .retain_window(key, b"test");

                // When
                set_window_name(fixture.borrow(), key, b"new name\0ignored", false);

                // Then
                fixture
                    .borrow()
                    .mux()
                    .with_registry(|registry| {
                        assert_eq!(
                            registry
                                .window(key)
                                .unwrap()
                                .name(),
                            b"new name",
                            "renamed bytes"
                        );
                    });
            }
        }
    }

    /// Rename delivery sees the committed name and an owned copy of the previous name.
    #[test]
    fn explicit_rename_publishes_old_and_new_names_after_commit() {
        use soma_config::options::option_owner::OptionOwner;
        use soma_events::event_registry::SinkKind;
        use soma_events::events::Events;
        use soma_events::payload::notification::Notification;
        use soma_kernel::geometry::Size;

        use crate::event_dispatch;
        use crate::event_dispatch::SinkExecutor;

        fn observe(server: ServerBorrow<'_>, notification: &Notification) {
            let data = notification.data();
            assert_eq!(
                data.get(b"old_name")
                    .unwrap(),
                b"old"
            );
            assert_eq!(
                data.get(b"new_name")
                    .unwrap(),
                b"new"
            );
            let window = data
                .window_key(b"window")
                .unwrap();
            let mux = server.mux();
            mux.with_registry(|registry| {
                assert_eq!(
                    registry
                        .window(window)
                        .unwrap()
                        .name(),
                    b"new"
                )
            });
            let globals = mux.globals();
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
        let window = S::window(fixture.borrow(), Size::default());
        set_window_name(fixture.borrow(), window, b"old", false);
        Events::new(
            fixture
                .borrow()
                .events()
                .dispatch(),
        )
        .add_sink(b"window-renamed", SinkKind::HookEvent);
        set_window_name(fixture.borrow(), window, b"new\0ignored", false);
        let options = fixture
            .borrow()
            .formats()
            .options(OptionOwner::Global);
        assert_eq!(
            options
                .string(b"@trace")
                .len(),
            1
        );
    }

    mod window_naming {
        use super::*;
        use crate::test_fixtures::PaneFixture;

        /// Disabled/unchanged/no-active checks do not consume changes; equal names suppress rename effects.
        #[test]
        fn rename_guards_and_format_changes_preserve_notification_boundaries() {
            use soma_config::options::option_owner::OptionOwner;
            use soma_events::event_registry::SinkKind;
            use soma_events::events::Events;
            use soma_events::payload::notification::Notification;

            use crate::event_dispatch;
            use crate::event_dispatch::SinkExecutor;

            fn observe(server: ServerBorrow<'_>, notification: &Notification) {
                let window = notification
                    .data()
                    .window_key(b"window")
                    .unwrap();
                let mux = server.mux();
                mux.with_registry(|registry| {
                    let pane = registry
                        .window(window)
                        .unwrap()
                        .active_key()
                        .unwrap();
                    assert!(
                        !registry
                            .pane(pane)
                            .unwrap()
                            .flags()
                            .contains(PaneFlags::CHANGED)
                    );
                });
                assert!(
                    !mux.deadlines()
                        .is_armed(DeadlineOwner::Window(window), DeadlineKind::WindowName)
                );
                let globals = mux.globals();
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
            let (pane, _) = S::build_pane_scene(server, 0);
            let mux = server.mux();
            let window = mux.with_registry(|registry| {
                registry
                    .pane(pane)
                    .unwrap()
                    .window_key()
                    .unwrap()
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
            .add_sink(b"window-renamed", SinkKind::HookEvent);
            for (active, enabled, changed, format, expected, count) in [
                (false, 1, true, b"first".as_slice(), b"".as_slice(), 0),
                (true, 0, true, b"first", b"", 0),
                (true, 1, false, b"first", b"", 0),
                (true, 1, true, b"first", b"first", 1),
                (true, 1, true, b"first", b"first", 1),
                (true, 1, true, b"next-#{window_width}", b"next-20", 2),
            ] {
                mux.with_registry_mut(|registry| {
                    let owner = registry
                        .window_mut(window)
                        .unwrap();
                    owner.set_active(active.then_some(pane));
                    owner
                        .options_mut()
                        .set_number(b"automatic-rename", enabled);
                    owner
                        .options_mut()
                        .set_string(b"automatic-rename-format", format, false);
                });
                Windows::commit_name_check(mux, window, pane, Timestamp::UNIX_EPOCH);
                mux.with_registry_mut(|registry| {
                    let owner = registry
                        .pane_mut(pane)
                        .unwrap();
                    owner.remove_flags(PaneFlags::CHANGED);
                    if changed {
                        owner.insert_flags(PaneFlags::CHANGED);
                    }
                });
                check_name(server, window);
                mux.with_registry(|registry| {
                    assert_eq!(
                        registry
                            .window(window)
                            .unwrap()
                            .name(),
                        expected
                    );
                    let pane = registry
                        .pane(pane)
                        .unwrap();
                    assert_eq!(
                        pane.flags()
                            .contains(PaneFlags::CHANGED),
                        changed && (!active || enabled == 0)
                    );
                });
                assert_eq!(
                    options
                        .string(b"@trace")
                        .len(),
                    count
                );
            }
            S::release_pane_scene(server, pane, &[]);
        }

        /// Given an expired rename interval, when checking a changed pane, then the format becomes its name.
        #[test]
        fn automatic_rename_expands_the_format_without_retaining_a_registry_borrow() {
            // Given
            let fixture = PaneFixture::new(0);
            let server = fixture
                .fixture()
                .borrow();
            let window = server
                .mux()
                .with_registry_mut(|registry| {
                    let pane = registry
                        .pane_mut(fixture.pane())
                        .unwrap();
                    let window = pane
                        .window_key()
                        .unwrap();
                    let owner = registry
                        .window_mut(window)
                        .unwrap();
                    owner.set_active(Some(fixture.pane()));
                    owner
                        .options_mut()
                        .set_number(b"automatic-rename", 1);
                    owner
                        .options_mut()
                        .set_string(b"automatic-rename-format", b"renamed-#{window_width}", false);
                    window
                });
            Windows::commit_name_check(server.mux(), window, fixture.pane(), Timestamp::UNIX_EPOCH);
            server
                .mux()
                .with_registry_mut(|registry| {
                    registry
                        .pane_mut(fixture.pane())
                        .unwrap()
                        .insert_flags(PaneFlags::CHANGED);
                });

            // When
            check_name(server, window);

            // Then
            server
                .mux()
                .with_registry(|registry| {
                    assert_eq!(
                        registry
                            .window(window)
                            .unwrap()
                            .name(),
                        b"renamed-20"
                    );
                    assert!(
                        !registry
                            .pane(fixture.pane())
                            .unwrap()
                            .flags()
                            .contains(PaneFlags::CHANGED)
                    );
                });
        }
    }

    mod rename_interval {
        use super::*;

        /// Given a changed active pane within the rename interval, when checked twice, then its timer stays armed.
        #[test]
        fn deferred_rename_arms_one_window_timer_without_clearing_the_pane_change() {
            use soma_runtime::runtime_startup;
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = S::ServerFixture::new();
            let mux = fixture
                .borrow()
                .mux();
            let (_, pane) = S::window_with_pane(fixture.borrow());
            let window = mux.with_registry_mut(|registry| {
                let pane_key = pane;
                let pane = registry
                    .pane_mut(pane)
                    .unwrap();
                pane.insert_flags(PaneFlags::CHANGED);
                let window = pane
                    .window_key()
                    .unwrap();
                let owner = registry
                    .window_mut(window)
                    .unwrap();
                owner.set_active(Some(pane_key));
                owner
                    .options_mut()
                    .set_number(b"automatic-rename", 1);
                window
            });

            // When
            for _ in 0..2 {
                Windows::commit_name_check(mux, window, pane, Timestamp::now());
                mux.with_registry_mut(|registry| {
                    registry
                        .pane_mut(pane)
                        .unwrap()
                        .insert_flags(PaneFlags::CHANGED);
                });
                check_name(fixture.borrow(), window);
            }

            // Then
            assert!(
                mux.deadlines()
                    .is_armed(DeadlineOwner::Window(window), DeadlineKind::WindowName),
                "rename timer"
            );
            mux.with_registry(|registry| {
                let pane = registry
                    .pane(pane)
                    .unwrap();
                assert!(
                    pane.flags()
                        .contains(PaneFlags::CHANGED),
                    "a deferred rename keeps the active pane change"
                );
            });
        }
    }
}
