use crate::app::core::CoreState;
use crate::app::log::LogBytes;
use crate::app::server_actions::ServerActions;
use crate::app::tmux::clean_name;
use crate::command::cmd::cmd_stringify_words;
use crate::config::options::{number as option_number, string as option_string};
use crate::format::FormatTree;
use crate::mux::model::WindowKey;
use crate::mux::session::SessionTime;
pub use crate::mux::window::Window;
use crate::mux::window::window_set_name;
use crate::platform::bytes::c_string_bytes;
pub use crate::platform::libc_bindings::timeval;
use crate::runtime::deadline::{DeadlineKind, DeadlineOwner, DueDeadline};
use bstr::BString;
use std::time::Duration;
use tokio::time::Instant;
pub const NAME_INTERVAL: i64 = 500_000;
pub const FORMAT_WINDOW: u32 = 0x40000000;
pub(crate) fn names_handle_due(window: &Window, due: DueDeadline) {
    let Some(key) = window.key else {
        return;
    };
    if due.owner != DeadlineOwner::Window(key) || due.kind != DeadlineKind::WindowName {
        return;
    }
    crate::log_debug!(
        "@{} name timer expired",
        window
            .id
            .get()
    );
}
fn name_time_expired(window: &Window, now: &timeval) -> i64 {
    let mut offset = timeval {
        tv_sec: now.tv_sec
            - window
                .name_time
                .tv_sec,
        tv_usec: now.tv_usec
            - window
                .name_time
                .tv_usec,
    };
    if offset.tv_usec < 0 {
        offset.tv_sec -= 1;
        offset.tv_usec += 1_000_000;
    }
    if offset.tv_sec != 0 || offset.tv_usec > NAME_INTERVAL {
        return 0;
    }
    NAME_INTERVAL - offset.tv_usec
}
pub fn check_window_name(core: &CoreState, key: WindowKey) {
    let snapshot = core.with_registry(|registry| {
        let window = registry
            .window(key)
            .expect("named window must be live");
        let active = window.active_key()?;
        let pane = registry
            .pane(active)
            .expect("active pane must be live");
        Some((
            window.id,
            active,
            pane.flags
                .contains(crate::mux::window::PaneFlags::CHANGED),
        ))
    });
    let Some((id, active, changed)) = snapshot else { return };
    let owner = crate::config::options::OptionOwner::Window(key);
    if option_number(core, owner, b"automatic-rename") == 0 {
        return;
    }
    if !changed {
        crate::log_debug!("@{} active pane not changed", id.get());
        return;
    }
    crate::log_debug!("@{} active pane changed", id.get());
    let sample = SessionTime::now();
    let now = timeval {
        tv_sec: sample.tv_sec,
        tv_usec: sample.tv_usec,
    };
    let time_left = core.with_registry(|registry| {
        name_time_expired(
            registry
                .window(key)
                .expect("named window must be live"),
            &now,
        )
    });
    if time_left != 0 {
        let deadline_owner = DeadlineOwner::Window(key);
        if !core.is_armed(deadline_owner, DeadlineKind::WindowName) {
            crate::log_debug!("@{} name timer queued ({} left)", id.get(), time_left);
            let order = core.with_registry(|registry| {
                registry
                    .window(key)
                    .expect("named window must be live")
                    .name_deadline_order
                    .expect("registered window has no name deadline order")
            });
            let deadline = Instant::now() + Duration::from_micros(time_left as u64);
            if core
                .try_arm(deadline_owner, DeadlineKind::WindowName, order, deadline)
                .is_err()
            {
                crate::fatalx!("out of memory");
            }
        } else {
            crate::log_debug!("@{} name timer already queued ({} left)", id.get(), time_left);
        }
        return;
    }
    core.with_registry_mut(|registry| {
        registry
            .window_mut(key)
            .expect("named window must be live")
            .name_time = now
    });
    core.disarm(DeadlineOwner::Window(key), DeadlineKind::WindowName);
    core.with_registry_mut(|registry| {
        registry
            .pane_mut(active)
            .expect("active pane must be live")
            .flags
            .remove(crate::mux::window::PaneFlags::CHANGED)
    });
    let new_name = format_window_name(core, key);
    let has_new_name = core.with_registry(|registry| {
        let window = registry
            .window(key)
            .expect("named window must be live");
        if new_name.as_slice()
            == window
                .name
                .as_slice()
        {
            crate::log_debug!("@{} name not changed (still {})", id.get(), LogBytes(&window.name));
            return false;
        }
        crate::log_debug!("@{} new name {} (was {})", id.get(), LogBytes(&new_name), LogBytes(&window.name));
        true
    });
    if has_new_name {
        window_set_name(core, key, &new_name, true);
        ServerActions::new(core).redraw_window_borders(key);
        ServerActions::new(core).status_window(key);
    }
}
pub fn default_window_name(core: &CoreState, key: WindowKey) -> BString {
    let source = core.with_registry(|registry| {
        let window = registry
            .window(key)
            .expect("named window must be live");
        let Some(active) = window.active_key() else {
            return BString::default();
        };
        let pane = registry
            .pane(active)
            .expect("active pane must be live");
        let command = cmd_stringify_words(
            pane.argv
                .iter()
                .map(|argument| argument.as_slice()),
        );
        if command.is_empty() {
            pane.shell
                .as_ref()
                .expect("active pane has a shell")
                .clone()
        } else {
            command
        }
    });
    parse_window_name(&source)
}
fn format_window_name(core: &CoreState, key: WindowKey) -> BString {
    let id = core.with_registry(|registry| {
        registry
            .window(key)
            .expect("rename window disappeared")
            .id
    });
    let mut format = FormatTree::new(core, None, None, (FORMAT_WINDOW | id.get()) as i32, 0);
    let mode = core.with_registry(|registry| {
        let window = registry
            .window(key)
            .expect("rename window disappeared");
        let pane = registry
            .pane(
                window
                    .active_key()
                    .expect("rename window has no active pane"),
            )
            .expect("rename pane disappeared");
        format.defaults_window(Some(window));
        format.set_pane(Some(pane));
        pane.current_mode_id()
    });
    if let Some(mode) = mode {
        format.add_mode_defaults(mode);
    }
    let template =
        option_string(core, crate::config::options::OptionOwner::Window(key), b"automatic-rename-format");
    format.expand(&template)
}
/// Extracts a command name with tmux's quoting, prefix and absolute-path byte rules.
pub(crate) fn parse_window_name(input: &[u8]) -> BString {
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
    clean_name(name, false).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    mod command_names {
        use super::*;

        /// Given quoted commands, paths and byte suffixes, when naming a window, then C's byte rules are retained.
        #[test]
        fn quoting_prefixes_basename_and_trimming_match_c() {
            // Given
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
                (b"\xc3\xa9x", b"\\303\\251x"),
                (b"\xffx", b""),
                (b"vim\0ignored", b"vim"),
            ];
            for &(input, expected) in cases {
                // When
                let name = parse_window_name(input);
                // Then
                assert_eq!(name.as_slice(), expected, "input {input:?}");
            }
        }
    }
}
