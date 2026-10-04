use crate::app::tmux::clean_name;
use crate::platform::bytes::c_string_bytes;
use crate::terminal::utf8::Utf8State;
use bstr::BString;
pub const NAME_INTERVAL: i64 = 500_000;
/// Extracts a command name with tmux's quoting, prefix and absolute-path byte rules.
pub(crate) fn parse_window_name(utf8: &Utf8State, input: &[u8]) -> BString {
    let input = c_string_bytes(input);
    let name = input
        .strip_prefix(b"\"")
        .unwrap_or(input);
    let name = name
        .split(|&byte| byte == b'"')
        .next()
        .unwrap();
    let name = name
        .strip_prefix(b"exec ")
        .unwrap_or(name);
    let start = match name
        .iter()
        .position(|byte| !matches!(byte, b' ' | b'-'))
    {
        Some(start) => start,
        None => name.len(),
    };
    let mut name = name[start..]
        .split(|&byte| byte == b' ')
        .next()
        .unwrap();

    // In the required UTF-8 locale, C's byte-wise alnum/punct classes are exactly ASCII graphic bytes.
    while name.len() > 1 && !name[name.len() - 1].is_ascii_graphic() {
        name = &name[..name.len() - 1];
    }
    if name.starts_with(b"/") {
        name = match name
            .iter()
            .rposition(|&byte| byte != b'/')
        {
            Some(end) => name[..=end]
                .rsplit(|&byte| byte == b'/')
                .next()
                .unwrap(),
            None => b"/",
        };
    }
    clean_name(utf8, name, false).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::deadline::{DeadlineKind, DeadlineOwner};
    use jiff::Timestamp;

    mod window_naming {
        use super::*;

        /// Given no command words, when naming a window, then the login-shell prefix and path are stripped.
        #[test]
        fn default_name_uses_the_active_panes_shell() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let pane = crate::mux::window::test_support::pane(&core, crate::geometry::Size::default());
            let window = core.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(pane)
                    .unwrap();
                pane.set_shell(BString::from(b"-/bin/sh"));
                pane.window_key()
                    .unwrap()
            });

            // When / Then
            assert_eq!(
                core.windows()
                    .default_name(window),
                b"sh",
                "shell-derived window name"
            );
        }

        /// Given an expired rename interval, when checking a changed pane, then the format becomes its name.
        #[test]
        fn automatic_rename_expands_the_format_without_retaining_a_registry_borrow() {
            // Given
            let fixture = crate::terminal::input::test_support::PaneFixture::new(0);
            let core = fixture.core();
            let window = core.with_registry_mut(|registry| {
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
                owner.set_active_key(Some(fixture.pane()));
                owner
                    .options_mut()
                    .set_number(b"automatic-rename", 1);
                owner
                    .options_mut()
                    .set_string(b"automatic-rename-format", b"renamed-#{window_width}", false);
                owner.touch_name_time(Timestamp::UNIX_EPOCH);
                window
            });

            // When
            core.windows()
                .check_name(window);

            // Then
            core.with_registry(|registry| {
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
            let core = crate::app::core::test_support::test_core();
            let pane = crate::mux::window::test_support::pane(&core, crate::geometry::Size::default());
            let window = core.with_registry_mut(|registry| {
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
                core.with_registry_mut(|registry| {
                    registry
                        .window_mut(window)
                        .unwrap()
                        .touch_name_time(Timestamp::now());
                });
                core.windows()
                    .check_name(window);
            }

            // Then
            assert!(core.is_armed(DeadlineOwner::Window(window), DeadlineKind::WindowName), "rename timer");
            core.with_registry(|registry| {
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

        /// Given a rename sample near a second boundary, when checked, then the interval keeps microseconds.
        #[test]
        fn elapsed_time_crosses_seconds_and_expires_at_the_exact_interval() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let mut window = crate::mux::window::test_support::window(&core, crate::geometry::Size::default());
            window.touch_name_time(Timestamp::new(123, 800_000_000).unwrap());
            let cases = [
                (123, 800_000, 500_000),
                (123, 800_001, 499_999),
                (124, 0, 300_000),
                (124, 299_999, 1),
                (124, 300_000, 0),
                (124, 300_001, 0),
                (125, 0, 0),
                (123, 799_999, 0),
            ];
            for (seconds, microseconds, expected) in cases {
                // When
                let remaining =
                    window.name_time_remaining(Timestamp::new(seconds, microseconds * 1_000).unwrap());
                // Then
                assert_eq!(remaining, expected, "sample {seconds}.{microseconds:06}");
            }
        }
    }

    mod command_names {
        use super::*;

        /// Given UTF-8 commands, naming preserves interior characters and trims non-ASCII suffix bytes.
        #[test]
        fn four_byte_characters_follow_command_name_boundaries() {
            // Given
            let ctype = crate::terminal::utf8::tests::utf8_fixture();
            let cases = [("exec /bin/w😀x arg", "w😀x"), ("\"w😀x arg\"", "w😀x"), ("w😀", "w")];

            for (input, expected) in cases {
                // When
                let name = parse_window_name(ctype.utf8(), input.as_bytes());
                // Then
                assert_eq!(name.as_slice(), expected.as_bytes(), "input {input:?}");
            }
        }

        /// Given quoted commands, paths and byte suffixes, when naming a window, then C's byte rules are retained.
        #[test]
        fn quoting_prefixes_basename_and_trimming_match_c() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let cases: &[(&[u8], &[u8])] = &[
                (b"vim", b"vim"),
                (b"\"exec  -vim foo\"", b"vim"),
                (b"--x", b"x"),
                (b"", b""),
                (b"  ", b""),
                (b"a/b/", b"a/b/"),
                (b"exec ", b""),
                (b"vim-.", b"vim-."),
                (b"vim\t\n", b"vim"),
                (b"vim\x7f\xff", b"vim"),
                (b"\t", b""),
                (b"vim\tfoo", b""),
                (b"vim\"ignored", b"vim"),
                (b" exec vim", b"exec"),
                (b"/a/b///", b"b"),
                (b"/", b"/"),
                (b"//", b"/"),
                (b"///", b"/"),
                (b"vim\xc3\xa9", b"vim"),
                (b"\xc3\xa9", b""),
                // Printable under the UTF-8 `LC_CTYPE` tmux selects, so not octal-escaped.
                (b"\xc3\xa9x", b"\xc3\xa9x"),
                (b"\xffx", b""),
                (b"vim\0ignored", b"vim"),
            ];
            for &(input, expected) in cases {
                // When
                let name = parse_window_name(core.utf8(), input);
                // Then
                assert_eq!(name.as_slice(), expected, "input {input:?}");
            }
        }
    }
}
