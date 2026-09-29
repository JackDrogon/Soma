use crate::app::log::LogBytes;
use crate::app::server_fn::{server_redraw_window_borders, server_status_window};
use crate::app::tmux::clean_name;
use crate::command::cmd::cmd_stringify_words;
use crate::config::options::{number as option_number, string as option_string};
use crate::format::FormatTree;
pub use crate::mux::window::Window;
use crate::mux::window::window_set_name;
use crate::platform::bytes::build_c_string_or_fatal;
use crate::platform::libc_bindings::CTypeMask;
pub use crate::platform::libc_bindings::NULL;
pub use crate::platform::libc_bindings::timeval;
use crate::platform::libc_bindings::{
    __ctype_b_loc, __xpg_basename, free, gettimeofday, strchr, strcspn, strlen, strncmp,
};
use crate::platform::xmalloc::xstrdup;
use crate::runtime::deadline::{DeadlineKind, DeadlineOwner, DueDeadline};
use bstr::BString;
use std::ffi::{CStr, c_char, c_void};
use std::ptr;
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
pub unsafe fn check_window_name(window_pointer: *mut Window) {
    let mut now = timeval {
        tv_sec: 0,
        tv_usec: 0,
    };
    let window = &*window_pointer;
    let Some(active_pane) = window
        .active()
        .as_ref()
    else {
        return;
    };
    let model = window.model();
    if option_number(model.state(), window.option_owner(), b"automatic-rename") == 0 {
        return;
    }
    if !active_pane
        .flags
        .contains(crate::mux::window::PaneFlags::CHANGED)
    {
        crate::log_debug!(
            "@{} active pane not changed",
            window
                .id
                .get()
        );
        return;
    }
    crate::log_debug!(
        "@{} active pane changed",
        window
            .id
            .get()
    );
    gettimeofday(&raw mut now, NULL);
    let time_left = name_time_expired(window, &now);
    if time_left != 0 {
        let key = window
            .key
            .expect("registered window has no model key");
        let owner = DeadlineOwner::Window(key);
        if !model.is_armed(owner, DeadlineKind::WindowName) {
            crate::log_debug!(
                "@{} name timer queued ({} left)",
                window
                    .id
                    .get(),
                time_left
            );
            let order = window
                .name_deadline_order
                .expect("registered window has no name deadline order");
            let deadline = Instant::now() + Duration::from_micros(time_left as u64);
            if model
                .try_arm(owner, DeadlineKind::WindowName, order, deadline)
                .is_err()
            {
                crate::fatalx!("out of memory");
            }
        } else {
            crate::log_debug!(
                "@{} name timer already queued ({} left)",
                window
                    .id
                    .get(),
                time_left
            );
        }
        return;
    }
    (*window_pointer).name_time = now;
    let key = (*window_pointer)
        .key
        .expect("registered window has no model key");
    model.disarm(DeadlineOwner::Window(key), DeadlineKind::WindowName);
    let window = &*window_pointer;
    let active_pane = &mut *window.active();
    active_pane
        .flags
        .remove(crate::mux::window::PaneFlags::CHANGED);
    let new_name = format_window_name(window);
    let current_name = &window.name;
    if new_name.as_slice() != current_name.as_slice() {
        crate::log_debug!(
            "@{} new name {} (was {})",
            window
                .id
                .get(),
            LogBytes::new(&new_name),
            LogBytes(current_name)
        );
        window_set_name(window_pointer, build_c_string_or_fatal(|value| value.bytes(&new_name)).as_ptr(), 1);
        server_redraw_window_borders(window_pointer);
        server_status_window(window_pointer);
    } else {
        crate::log_debug!(
            "@{} name not changed (still {})",
            window
                .id
                .get(),
            LogBytes(current_name)
        );
    }
}
pub fn default_window_name(window: &Window) -> BString {
    let active_pane = window.active();
    // SAFETY: selected panes remain registered while their owning window is live.
    let Some(pane) = (unsafe { active_pane.as_ref() }) else {
        return parse_window_name(c"");
    };
    let command = cmd_stringify_words(
        pane.argv
            .iter()
            .map(|argument| argument.as_slice()),
    );
    let source: &[u8] = if command.is_empty() {
        pane.shell
            .as_ref()
            .expect("active pane has a shell")
            .as_slice()
    } else {
        command.as_slice()
    };
    let source = build_c_string_or_fatal(|value| value.bytes(source));
    parse_window_name(source.as_c_str())
}
fn format_window_name(window: &Window) -> BString {
    // SAFETY: the target pointers remain valid during this synchronous expansion.
    unsafe {
        let model = window.model();
        let mut format = FormatTree::new(
            model,
            ptr::null_mut(),
            None,
            (FORMAT_WINDOW
                | window
                    .id
                    .get()) as i32,
            0,
        );
        format.defaults_window(Some(window));
        format.defaults_pane(&*window.active());
        let template = option_string(model.state(), window.option_owner(), b"automatic-rename-format");
        let name = format.expand(&template);
        name
    }
}
pub fn parse_window_name(input: &CStr) -> BString {
    // SAFETY: all pointer walks stay within the writable duplicate until it is freed.
    unsafe {
        let copy = xstrdup(input.as_ptr());
        let mut name = copy;
        if *name == b'"' as c_char {
            name = name.offset(1);
        }
        *name.offset(strcspn(name, c"\"".as_ptr()) as isize) = 0;
        if strncmp(name, c"exec ".as_ptr(), 5) == 0 {
            name = name.offset(5);
        }
        while *name == b' ' as c_char || *name == b'-' as c_char {
            name = name.offset(1);
        }
        let separator = strchr(name, b' ' as i32);
        if !separator.is_null() {
            *separator = 0;
        }
        if *name != 0 {
            let mut end = name.offset(strlen(name) as isize - 1);
            while end > name
                && *(*__ctype_b_loc()).offset(*end as u8 as i32 as isize) as i32
                    & CTypeMask::_ISalnum.0 as i32 as u16 as i32
                    == 0
                && *(*__ctype_b_loc()).offset(*end as u8 as i32 as isize) as i32
                    & CTypeMask::_ISpunct.0 as i32 as u16 as i32
                    == 0
            {
                *end = 0;
                end = end.offset(-1);
            }
        }
        if *name == b'/' as c_char {
            name = __xpg_basename(name);
        }
        let cleaned = clean_name(CStr::from_ptr(name).to_bytes(), false);
        free(copy.cast::<c_void>());
        cleaned.unwrap_or_default()
    }
}
