use super::ServerBorrow;
use crate::config::options::OptionOwner;
use crate::events::payload::window_notifications::prepare_window_renamed;
use crate::format::{FormatFlags, FormatTag, FormatTree};
use crate::kernel::model_key::WindowKey;
use crate::kernel::target::ResolvedTarget;
use crate::mux::SessionChoice;
use crate::mux::window::Windows;
use crate::server::ServerActions;
use jiff::Timestamp;

/// Cleans and commits the name before publishing the previous and current name bytes.
/// Port of `window_set_name()`; rejected names leave the window unchanged, and input ends at the first NUL.
pub fn set_window_name(server: ServerBorrow<'_>, window: WindowKey, new_name: &[u8], untrusted: bool) {
    let mux = server.mux();
    // Step 1: apply the existing name policy before changing model state.
    let Some(name) = crate::platform::text_diagnostics::clean_name(
        mux.widths(),
        crate::text::c_string_bytes(new_name),
        untrusted,
    ) else {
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
    crate::server::event_dispatch::fire(server, prepare_window_renamed(mux, window, target, &previous_name));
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
        crate::log_debug!("@{} active pane not changed", id.get());
        return;
    }
    crate::log_debug!("@{} active pane changed", id.get());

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
    use super::*;
    use crate::deadline::{DeadlineKind, DeadlineOwner};
    use crate::events::Events;
    use crate::kernel::geometry::Size;
    use crate::mux::test_support::window;
    use crate::mux::window::PaneFlags;
    use crate::server::test_support::{self as S, probe};

    mod lifecycle {
        mod orchestration {
            use crate::mux::test_support::{model_registry, window_empty, window_registry_mut};
            use crate::server::test_support as S;
            use crate::server::window_name::set_window_name;

            /// Given a registered window, when renamed with a C-string suffix, then only bytes before NUL survive.
            #[test]
            fn renaming_truncates_at_the_c_string_boundary() {
                // Given
                let fixture = S::ServerFixture::new();
                let key = fixture
                    .borrow()
                    .mux()
                    .with_registry_mut(|registry| {
                        let key = window_registry_mut::create_window(
                            &mut registry.window_registry_mut(),
                            window_empty(),
                        );
                        model_registry::pin_window(registry, key).unwrap();
                        key
                    });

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
        let fixture = S::ServerFixture::new();
        let window = crate::mux::test_support::quiet_window(
            fixture
                .borrow()
                .mux(),
        );
        set_window_name(fixture.borrow(), window, b"old", false);
        let seen = std::rc::Rc::new(std::cell::Cell::new(0));
        let observed = std::rc::Rc::clone(&seen);
        Events::new(
            fixture
                .borrow()
                .events()
                .dispatch(),
        )
        .add_sink(
            b"window-renamed",
            probe::sink(move |event| {
                let mux = event
                    .server()
                    .mux();
                assert_eq!(
                    event
                        .data()
                        .get(b"old_name")
                        .unwrap(),
                    b"old"
                );
                assert_eq!(
                    event
                        .data()
                        .get(b"new_name")
                        .unwrap(),
                    b"new"
                );
                mux.with_registry(|registry| {
                    assert_eq!(
                        registry
                            .window(window)
                            .unwrap()
                            .name(),
                        b"new"
                    )
                });
                observed.set(observed.get() + 1);
            }),
        );
        set_window_name(fixture.borrow(), window, b"new\0ignored", false);
        assert_eq!(seen.get(), 1);
    }

    mod window_naming {
        use super::*;
        use crate::server::test_support::PaneFixture;

        /// Disabled/unchanged/no-active checks do not consume changes; equal names suppress rename effects.
        #[test]
        fn rename_guards_and_format_changes_preserve_notification_boundaries() {
            let fixture = PaneFixture::new(0);
            let server = fixture
                .fixture()
                .borrow();
            let mux = server.mux();
            let pane = fixture.pane();
            let window = mux.with_registry(|registry| {
                registry
                    .pane(pane)
                    .unwrap()
                    .window_key()
                    .unwrap()
            });
            let renames = std::rc::Rc::new(std::cell::Cell::new(0));
            let observed = std::rc::Rc::clone(&renames);
            Events::new(
                server
                    .events()
                    .dispatch(),
            )
            .add_sink(
                b"window-renamed",
                probe::sink(move |event| {
                    let mux = event
                        .server()
                        .mux();
                    let deadlines = mux
                        .deadlines()
                        .records();
                    mux.with_registry(|registry| {
                        assert!(
                            !registry
                                .pane(pane)
                                .unwrap()
                                .flags()
                                .contains(PaneFlags::CHANGED)
                        );
                    });
                    assert!(
                        !deadlines
                            .borrow()
                            .is_armed(DeadlineOwner::Window(window), DeadlineKind::WindowName)
                    );
                    observed.set(observed.get() + 1);
                }),
            );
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
                    window::set_active_key(owner, active.then_some(pane));
                    owner
                        .options_mut()
                        .set_number(b"automatic-rename", enabled);
                    owner
                        .options_mut()
                        .set_string(b"automatic-rename-format", format, false);
                    window::touch_name_time(owner, Timestamp::UNIX_EPOCH);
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
                assert_eq!(renames.get(), count);
            }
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
                    pane.insert_flags(crate::mux::window::PaneFlags::CHANGED);
                    let window = pane
                        .window_key()
                        .unwrap();
                    let owner = registry
                        .window_mut(window)
                        .unwrap();
                    window::set_active_key(owner, Some(fixture.pane()));
                    owner
                        .options_mut()
                        .set_number(b"automatic-rename", 1);
                    owner
                        .options_mut()
                        .set_string(b"automatic-rename-format", b"renamed-#{window_width}", false);
                    window::touch_name_time(owner, Timestamp::UNIX_EPOCH);
                    window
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
                            .contains(crate::mux::window::PaneFlags::CHANGED)
                    );
                });
        }
    }

    mod rename_interval {
        use super::*;

        /// Given a changed active pane within the rename interval, when checked twice, then its timer stays armed.
        #[test]
        fn deferred_rename_arms_one_window_timer_without_clearing_the_pane_change() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = S::ServerFixture::new();
            let mux = fixture
                .borrow()
                .mux();
            let pane = crate::ui::test_support::pane(
                fixture
                    .borrow()
                    .ui(),
                Size::default(),
            );
            let window = mux.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(pane)
                    .unwrap();
                pane.insert_flags(crate::mux::window::PaneFlags::CHANGED);
                let window = pane
                    .window_key()
                    .unwrap();
                let owner = registry
                    .window_mut(window)
                    .unwrap();
                owner
                    .options_mut()
                    .set_number(b"automatic-rename", 1);
                window
            });

            // When
            for _ in 0..2 {
                mux.with_registry_mut(|registry| {
                    window::touch_name_time(
                        registry
                            .window_mut(window)
                            .unwrap(),
                        Timestamp::now(),
                    );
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
                        .contains(crate::mux::window::PaneFlags::CHANGED),
                    "a deferred rename keeps the active pane change"
                );
            });
        }
    }
}
