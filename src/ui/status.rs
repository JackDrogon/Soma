use crate::app::core::CoreHandle;
use crate::app::log::{fatalx, log_debug};
use crate::app::server::clients as server_clients;
use crate::app::server::server_add_message;
pub use crate::app::server_client::client;
use crate::app::server_client::server_client_clear_overlay;
use crate::app::tmux::global_s_options;
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_queue::cmdq_append;
use crate::command::cmd_queue::cmdq_get_callback1;
use crate::config::options::options_string_to_style;
use crate::format::draw::format_draw;
use crate::format::{
    format_add, format_create, format_create_defaults, format_defaults, format_expand_time, format_free,
};
pub use crate::mux::session::session;
use crate::platform::bytes::{ByteWriter, build_c_string_or_fatal};
use crate::platform::opaque::OpaqueCString;
use crate::platform::xmalloc::xmalloc;
use crate::runtime::deadline::{DeadlineKind, DeadlineOwner, DueDeadline};
use crate::terminal::colour::{AnsiColour, Colour};
pub use crate::terminal::grid::Cell;
use crate::terminal::grid::{grid_cells_equal, grid_compare};
pub use crate::terminal::screen::{CursorStyle, Screen};
use crate::terminal::screen::{ScreenMode, screen_free, screen_init, screen_resize};
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::screen_write::{screen_write_cursormove, screen_write_fast_copy, screen_write_putc};
use crate::terminal::style::{
    Align, Style, style_apply, style_ranges_free, style_ranges_get_range, style_ranges_init,
};
pub use crate::terminal::style::{format_tree, style_line_entry, style_range};
use crate::terminal::tty::TtyFlags;
pub use crate::terminal::tty::tty;
use crate::terminal::tty_keys::MouseEvent;
use crate::ui::prompt::{
    PromptCallbacks, prompt_closed, prompt_create, prompt_draw, prompt_free, prompt_incremental_start,
    prompt_key, prompt_mouse, prompt_set_options, prompt_update,
};
pub use crate::ui::prompt::{
    prompt_create_data, prompt_draw_data, prompt_key_result, prompt_result, prompt_type,
};
use std::ptr;
use std::time::Duration;
use tokio::time::Instant;

use crate::command::cmd::{CmdFlow, CmdResult};
pub use crate::command::cmd_queue::cmdq_item;

use crate::config::options::OptionEntry;

use crate::config::options::{
    options_array_get_index, options_array_item_string, options_get, options_get_number, options_get_string,
};

pub use crate::config::key_string::Key;
use crate::platform::libc_bindings::{free, memcpy, strcmp, strlen};
#[repr(C)]
pub struct status_line {
    pub screen: Screen,
    pub active: *mut Screen,
    pub references: i32,
    pub prompt_cx: u32,
    pub style: Cell,
    pub entries: [style_line_entry; 5],
}

/// Repeated status or pane input keeps its typed capture until prompt teardown.
pub type status_prompt_input_cb =
    Box<dyn FnMut(*mut client, *const ::core::ffi::c_char, prompt_key_result) -> prompt_result>;
pub const MOUSE_MASK_BUTTONS: i32 = 195;
pub const MOUSE_MASK_DRAG: i32 = 32;
pub const MOUSE_BUTTON_1: i32 = 0;
pub const PROMPT_SINGLE: i32 = 1;
pub const PROMPT_INCREMENTAL: i32 = 4;
pub const PROMPT_ACCEPT: i32 = 0x20;
pub const PROMPT_NOFREEZE: i32 = 0x100;
pub const CLIENT_REDRAWWINDOW: i32 = 8;
pub const CLIENT_REDRAWSTATUS: i32 = 0x10;
pub const CLIENT_REDRAWBORDERS: i32 = 0x400;
pub const CLIENT_CONTROL: i32 = 0x2000;
pub const CLIENT_STATUSFORCE: i32 = 0x80000;
pub const CLIENT_STATUSOFF: i32 = 0x800000;
pub const CLIENT_REDRAWSTATUSALWAYS: i32 = 0x1000000;
pub const CLIENT_REDRAWOVERLAY: i32 = 0x2000000;
pub const CLIENT_REDRAWMENU: i32 = 0x20000000;
pub const CLIENT_ALLREDRAWFLAGS: i32 = CLIENT_REDRAWWINDOW
    | CLIENT_REDRAWSTATUS
    | CLIENT_REDRAWSTATUSALWAYS
    | CLIENT_REDRAWBORDERS
    | CLIENT_REDRAWOVERLAY
    | CLIENT_REDRAWMENU;
pub const FORMAT_STATUS: i32 = 1;
pub const FORMAT_FORCE: i32 = 2;
pub const FORMAT_NONE: i32 = 0;
unsafe fn status_client_deadline(c: *mut client) -> (CoreHandle, DeadlineOwner) {
    let core = (*c)
        .core_handle
        .expect("client missing core handle");
    let key = (*c)
        .model_key
        .expect("client missing model key");
    (core, DeadlineOwner::Client(key))
}

unsafe fn status_arm_deadline(c: *mut client, kind: DeadlineKind, after: Duration) {
    let (core, owner) = status_client_deadline(c);
    let order = match kind {
        DeadlineKind::ClientStatus => (*c).status_deadline_order,
        DeadlineKind::ClientMessage => (*c).message_deadline_order,
        _ => panic!("unexpected status deadline kind: {:?}", kind),
    }
    .expect("client missing status deadline order");
    core.try_arm(owner, kind, order, Instant::now() + after)
        .unwrap_or_else(|_| {
            fatalx(
                b"status deadline registration failed\0"
                    .as_ptr()
                    .cast(),
            )
        });
}

unsafe fn status_timer_due(c: *mut client) {
    let mut s: *mut session = (*c).session;
    if s.is_null() {
        return;
    }
    if (*c)
        .message_string
        .is_none()
        && (*c)
            .prompt
            .is_null()
    {
        (*c).flags |= CLIENT_REDRAWSTATUS as u64;
    }
    let interval = options_get_number((*s).options, b"status-interval\0".as_ptr() as *const ::core::ffi::c_char);
    if interval != 0 {
        status_arm_deadline(c, DeadlineKind::ClientStatus, Duration::from_secs(interval as u64));
    }
    log_debug(b"client %p, status interval %d\0".as_ptr() as *const ::core::ffi::c_char, c, interval as i32);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn status_timer_start(mut c: *mut client) {
    let mut s: *mut session = (*c).session;
    let (core, owner) = status_client_deadline(c);
    core.disarm(owner, DeadlineKind::ClientStatus);
    if !s.is_null() && options_get_number((*s).options, b"status\0".as_ptr() as *const ::core::ffi::c_char) != 0
    {
        status_timer_due(c);
    }
}

pub(crate) unsafe fn status_handle_deadline(c: *mut client, due: DueDeadline) {
    let (_, owner) = status_client_deadline(c);
    assert_eq!(due.owner, owner, "status deadline owner changed");
    match due.kind {
        DeadlineKind::ClientStatus => status_timer_due(c),
        DeadlineKind::ClientMessage => status_message_clear(c),
        _ => panic!("unexpected status deadline kind: {:?}", due.kind),
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn status_timer_start_all() {
    let mut c: *mut client = ptr::null_mut();
    c = server_clients.tqh_first;
    while !c.is_null() {
        status_timer_start(c);
        c = (*c)
            .entry
            .tqe_next;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn status_update_cache(mut s: *mut session) {
    (*s).statuslines = options_get_number((*s).options, c"status".as_ptr()) as u32;
    if (*s).statuslines == 0 {
        (*s).statusat = -1;
    } else if options_get_number((*s).options, b"status-position\0".as_ptr() as *const ::core::ffi::c_char) == 0
    {
        (*s).statusat = 0;
    } else {
        (*s).statusat = 1;
    };
}
fn status_bottom_line(height: u32, lines: u32) -> i32 {
    // A terminal size reply may report fewer rows than the configured status lines.
    height.wrapping_sub(lines) as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn status_at_line(mut c: *mut client) -> i32 {
    let mut s: *mut session = (*c).session;
    if (*c).flags & (CLIENT_STATUSOFF | CLIENT_CONTROL) as u64 != 0 {
        return -1;
    }
    if (*s).statusat != 1 {
        return (*s).statusat;
    }
    return status_bottom_line(
        (*c).tty
            .height,
        status_line_size(c),
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn status_line_size(mut c: *mut client) -> u32 {
    let mut s: *mut session = (*c).session;
    if (*c).flags & (CLIENT_STATUSOFF | CLIENT_CONTROL) as u64 != 0 {
        return 0;
    }
    if s.is_null() {
        return options_get_number(global_s_options, b"status\0".as_ptr() as *const ::core::ffi::c_char) as u32;
    }
    return (*s).statuslines;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn status_prompt_line_at(mut c: *mut client) -> u32 {
    let mut s: *mut session = (*c).session;
    let mut line: u32 = 0;
    let mut lines: u32 = 0;
    lines = status_line_size(c);
    if lines == 0 {
        return 0;
    }
    line = options_get_number((*s).options, c"message-line".as_ptr()) as u32;
    if line >= lines {
        return lines - 1;
    }
    return line;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn status_get_range(mut c: *mut client, mut x: u32, mut y: u32) -> *mut style_range {
    let mut sl: *mut status_line = &raw mut (*c).status;
    if y as usize
        >= (*sl)
            .entries
            .len()
    {
        return ptr::null_mut();
    }
    return style_ranges_get_range(
        &raw mut (*(&raw mut (*sl).entries as *mut style_line_entry).offset(y as isize)).ranges,
        x,
    );
}
unsafe fn status_push_screen(mut c: *mut client) {
    let mut sl: *mut status_line = &raw mut (*c).status;
    if (*sl).active == &raw mut (*sl).screen {
        (*sl).active = Box::into_raw(Box::new(Screen::default()));
        screen_init(
            (*sl).active,
            (*c).tty
                .width,
            status_line_size(c),
            0,
        );
    }
    (*sl).references += 1;
}
unsafe fn status_pop_screen(mut c: *mut client) {
    let mut sl: *mut status_line = &raw mut (*c).status;
    (*sl).references -= 1;
    if (*sl).references == 0 {
        screen_free((*sl).active);
        drop(Box::from_raw((*sl).active));
        (*sl).active = &raw mut (*sl).screen;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn status_init(mut c: *mut client) {
    let mut sl: *mut status_line = &raw mut (*c).status;
    for entry in &mut (*sl).entries {
        style_ranges_init(&raw mut entry.ranges);
    }
    screen_init(
        &raw mut (*sl).screen,
        (*c).tty
            .width,
        1,
        0,
    );
    (*sl).active = &raw mut (*sl).screen;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn status_free(mut c: *mut client) {
    let mut sl: *mut status_line = &raw mut (*c).status;
    for entry in &mut (*sl).entries {
        style_ranges_free(&raw mut entry.ranges);
        free(entry.expanded as *mut ::core::ffi::c_void);
    }
    if (*sl).active != &raw mut (*sl).screen {
        screen_free((*sl).active);
        drop(Box::from_raw((*sl).active));
    }
    screen_free(&raw mut (*sl).screen);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn status_redraw(mut c: *mut client) -> i32 {
    let mut sl: *mut status_line = &raw mut (*c).status;
    let mut sle: *mut style_line_entry = ptr::null_mut();
    let mut s: *mut session = (*c).session;
    let mut ctx: ScreenWriter = ScreenWriter::default();
    let mut gc: Cell = Cell::default();
    let mut lines: u32 = 0;
    let mut i: u32 = 0;
    let mut n: u32 = 0;
    let mut width: u32 = (*c)
        .tty
        .width;
    let mut flags: i32 = 0;
    let mut force: i32 = 0;
    let mut changed: i32 = 0;
    let mut o: *mut OptionEntry = ptr::null_mut();
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut expanded: *mut ::core::ffi::c_char = ptr::null_mut();
    log_debug(
        b"%s enter\0".as_ptr() as *const ::core::ffi::c_char,
        b"status_redraw\0".as_ptr() as *const ::core::ffi::c_char,
    );
    if (*sl).active != &raw mut (*sl).screen {
        fatalx(b"not the active screen\0".as_ptr() as *const ::core::ffi::c_char);
    }
    lines = status_line_size(c);
    if (*c)
        .tty
        .height
        == 0
        || lines == 0
    {
        return 1;
    }
    flags = FORMAT_STATUS;
    if (*c).flags & CLIENT_STATUSFORCE as u64 != 0 {
        flags |= FORMAT_FORCE;
    }
    ft = format_create(
        (*c).core_handle
            .expect("client missing core handle"),
        c,
        ptr::null_mut(),
        FORMAT_NONE,
        flags,
    );
    format_defaults(ft, c, ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
    style_apply(&raw mut gc, (*s).options, b"status-style\0".as_ptr() as *const ::core::ffi::c_char, ft);
    // Colour options still hold the C encoding.
    let fg = Colour::try_from(options_get_number(
        (*s).options,
        b"status-fg\0".as_ptr() as *const ::core::ffi::c_char,
    ) as i32)
    .expect("colour options hold encoded colours");
    if !fg.is_default_or_terminal() {
        gc.foreground = fg;
    }
    let bg = Colour::try_from(options_get_number(
        (*s).options,
        b"status-bg\0".as_ptr() as *const ::core::ffi::c_char,
    ) as i32)
    .expect("colour options hold encoded colours");
    if !bg.is_default_or_terminal() {
        gc.background = bg;
    }
    if grid_cells_equal(&raw mut gc, &raw mut (*sl).style) == 0 {
        force = 1;
        memcpy(
            &raw mut (*sl).style as *mut ::core::ffi::c_void,
            &raw mut gc as *const ::core::ffi::c_void,
            size_of::<Cell>(),
        );
    }
    let status_line = &*sl;
    let status_screen = &status_line.screen;
    let status_grid = &*status_screen.grid;
    if status_grid.width != width || status_grid.height != lines {
        screen_resize(&raw mut (*sl).screen, width, lines, false);
        force = 1;
        changed = force;
    }
    ctx = ScreenWriter::start(&raw mut (*sl).screen);
    o = options_get((*s).options, b"status-format\0".as_ptr() as *const ::core::ffi::c_char);
    if o.is_null() {
        let cells = width as usize * lines as usize;
        for _ in 0..cells {
            screen_write_putc(&raw mut ctx, &raw mut gc, b' ');
        }
    } else {
        i = 0;
        while i < lines {
            screen_write_cursormove(&raw mut ctx, Some(0), Some(i), false);
            let item = options_array_get_index(o, i);
            if item.is_null() {
                n = 0;
                while n < width {
                    screen_write_putc(&raw mut ctx, &raw mut gc, b' ');
                    n += 1;
                }
            } else {
                sle = (&raw mut (*sl).entries as *mut style_line_entry).offset(i as isize);
                expanded = format_expand_time(ft, options_array_item_string(item));
                if force == 0
                    && !(*sle)
                        .expanded
                        .is_null()
                    && strcmp(expanded, (*sle).expanded) == 0
                {
                    free(expanded as *mut ::core::ffi::c_void);
                } else {
                    changed = 1;
                    n = 0;
                    while n < width {
                        screen_write_putc(&raw mut ctx, &raw mut gc, b' ');
                        n += 1;
                    }
                    screen_write_cursormove(&raw mut ctx, Some(0), Some(i), false);
                    style_ranges_free(&raw mut (*sle).ranges);
                    format_draw(&raw mut ctx, &raw mut gc, width, expanded, &raw mut (*sle).ranges, 0);
                    free((*sle).expanded as *mut ::core::ffi::c_void);
                    (*sle).expanded = expanded;
                }
            }
            i += 1;
        }
    }
    ctx.finish();
    format_free(ft);
    log_debug(
        b"%s exit: force=%d, changed=%d\0".as_ptr() as *const ::core::ffi::c_char,
        b"status_redraw\0".as_ptr() as *const ::core::ffi::c_char,
        force,
        changed,
    );
    return (force != 0 || changed != 0) as i32;
}
#[cfg(test)]
mod tests {
    #[test]
    fn bottom_status_position_is_signed_when_lines_exceed_client_height() {
        assert_eq!(super::status_bottom_line(2, 5), -3);
        assert_eq!(super::status_bottom_line(0, 0), 0);
        assert_eq!(super::status_bottom_line(10, 2), 8);
    }

    mod status_message {
        //! Who owns a status-line message, and what "no message" means.
        //!
        //! The message used to be a `char *` the client both pointed at and freed, so
        //! NULL meant no message and a non-NULL empty string meant an empty message.
        //! The native owner preserves that distinction for exactly as long as the client
        //! shows the message. These cases pin that
        //! distinction, the raw bytes a message may carry, and the release points.
        //!
        //! The client here is allocated the way the server allocates one, minus
        //! everything showing a message does not read. `delay` is `0` throughout: a
        //! message that never expires is the only case that needs neither a session to
        //! read `display-time` from nor a running event loop to arm a deadline. The
        //! expiry path is not directly asserted by these tests or the existing PTY evidence.
        //!
        //! Allocation failure ends the process, so those cases go through the shared
        //! [`crate::platform::alloc_failure_harness`] instead of being observed here.

        use std::ffi::{CStr, CString};
        use std::mem::MaybeUninit;

        use crate::app::log::{log_add_level, log_open};
        use crate::app::server::tests::message::MessageLog;
        use crate::app::tmux::{global_options, global_s_options};
        use crate::config::options::{
            OptionStore, options_create, options_default, options_free, options_search,
        };
        use crate::platform::alloc_failure_harness::{
            arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root, run_child,
        };
        use crate::terminal::tty::tty;

        use super::super::*;

        /// Gives one option its table default in an already-created set.
        unsafe fn default_option(set: *mut OptionStore, name: &CStr) {
            let entry = options_search(name.as_ptr());
            assert!(!entry.is_null(), "{name:?} is not a known option");
            assert!(!options_default(set, entry).is_null());
        }

        /// The options the status line reads beyond the message log's own.
        ///
        /// `status` decides how tall the pushed message screen is, and it is read from
        /// the session options because this client has no session; `extended-keys` is
        /// read by every screen this creates.
        struct StatusOptions;

        impl StatusOptions {
            unsafe fn install() -> Self {
                assert!(global_s_options.is_null(), "another test left session options behind",);
                global_s_options = options_create(None);
                default_option(global_s_options, c"status");
                default_option(global_options, c"extended-keys");
                Self
            }
        }

        impl Drop for StatusOptions {
            fn drop(&mut self) {
                unsafe {
                    options_free(global_s_options);
                    global_s_options = ptr::null_mut();
                }
            }
        }

        /// A client that can show a message, and the process-wide state showing one
        /// reads. Dropping it tears the client down the way the server does, which is
        /// also where a message the test left behind has to be released.
        struct MessageClient {
            storage: Box<MaybeUninit<client>>,
            /// Owns the bytes `(*c).name` points at.
            _name: CString,
            _status_options: StatusOptions,
            log: MessageLog,
        }

        impl MessageClient {
            fn new(name: &str) -> Self {
                let log = unsafe { MessageLog::new(1000, 0) };
                let status_options = unsafe { StatusOptions::install() };

                let name = CString::new(name).expect("client name with an interior NUL");
                let mut storage = Box::<MaybeUninit<client>>::new(MaybeUninit::zeroed());
                unsafe {
                    let c = storage.as_mut_ptr();
                    ptr::addr_of_mut!((*c).tty).write(tty::new());
                    ptr::addr_of_mut!((*c).message_string).write(None);
                    (*c).fd = -1;
                    (*c).name = name.as_ptr();
                    status_init(c);
                }

                Self {
                    storage,
                    _name: name,
                    _status_options: status_options,
                    log,
                }
            }

            fn pointer(&mut self) -> *mut client {
                self.storage
                    .as_mut_ptr()
            }

            /// The message this client is showing, as the bytes a reader sees, or
            /// `None` when it is showing none.
            fn shown(&self) -> Option<Vec<u8>> {
                unsafe {
                    (*self
                        .storage
                        .as_ptr())
                    .message_string
                    .as_ref()
                }
                .map(|message| {
                    message
                        .as_bytes()
                        .to_vec()
                })
            }

            fn tty_flags(&self) -> TtyFlags {
                unsafe {
                    (*self
                        .storage
                        .as_ptr())
                    .tty
                    .flags
                }
            }

            /// How many owners the status line has: the message pushes one screen and
            /// has to pop exactly that one back.
            fn screen_references(&self) -> i32 {
                unsafe {
                    (*self
                        .storage
                        .as_ptr())
                    .status
                    .references
                }
            }

            /// What the server log recorded, oldest first.
            fn logged(&self) -> Vec<Vec<u8>> {
                self.log
                    .stored()
                    .into_iter()
                    .map(|(text, _number)| text)
                    .collect()
            }

            fn show(&mut self, build: impl FnOnce(&mut ByteWriter)) {
                unsafe { status_message_set(self.pointer(), 0, 0, 0, 0, build) };
            }
        }

        impl Drop for MessageClient {
            fn drop(&mut self) {
                unsafe {
                    let c = self
                        .storage
                        .as_mut_ptr();
                    status_message_clear(c);
                    status_free(c);
                }
            }
        }

        /// The message is an arbitrary byte string: it reached the status line through
        /// `%s`, which never required UTF-8.
        #[test]
        fn a_message_keeps_its_raw_bytes() {
            let mut client = MessageClient::new("raw-bytes");

            client.show(|message| message.bytes(b"broken \xff\xfe utf-8"));

            assert_eq!(
                client
                    .shown()
                    .as_deref(),
                Some(&b"broken \xff\xfe utf-8"[..]),
            );
        }

        /// `xvasprintf` produced a C string and the status line still draws it with
        /// `%s`, so a message ends at its first NUL rather than carrying bytes no
        /// reader could reach.
        #[test]
        fn a_message_ends_at_its_first_nul() {
            let mut client = MessageClient::new("first-nul");

            client.show(|message| message.bytes(b"visible\0hidden"));

            assert_eq!(
                client
                    .shown()
                    .as_deref(),
                Some(&b"visible"[..])
            );
        }

        /// Preserve the old non-NULL empty string: a client showing an empty message
        /// is still showing a message rather than the normal status.
        #[test]
        fn an_empty_message_is_still_a_message() {
            let mut client = MessageClient::new("empty");
            assert_eq!(client.shown(), None, "a new client is showing a message");

            client.show(|_message| {});

            assert_eq!(
                client
                    .shown()
                    .as_deref(),
                Some(&b""[..])
            );
        }

        /// Showing a message freezes the terminal under it, and clearing it hands the
        /// terminal back and releases the message.
        #[test]
        fn clearing_a_message_releases_it_and_the_terminal() {
            let mut client = MessageClient::new("clear");
            client.show(|message| message.bytes(b"shown"));
            assert!(
                client
                    .tty_flags()
                    .contains(TtyFlags::FREEZE | TtyFlags::NO_CURSOR)
            );
            assert_eq!(client.screen_references(), 1);

            unsafe { status_message_clear(client.pointer()) };

            assert_eq!(client.shown(), None);
            assert!(
                !client
                    .tty_flags()
                    .intersects(TtyFlags::FREEZE | TtyFlags::NO_CURSOR)
            );
            assert_eq!(client.screen_references(), 0);
        }

        /// Every key press clears the message first, so clearing one that is not there
        /// has to stay free -- in particular it must not pop a screen nobody pushed.
        #[test]
        fn clearing_without_a_message_changes_nothing() {
            let mut client = MessageClient::new("clear-idle");
            let references = client.screen_references();

            unsafe { status_message_clear(client.pointer()) };

            assert_eq!(client.shown(), None);
            assert_eq!(client.screen_references(), references);
            assert_eq!(client.tty_flags(), TtyFlags::empty());
        }

        /// A new message replaces the one before it, which is released rather than
        /// leaked, and the screen it pushed is popped before the new one pushes again.
        #[test]
        fn a_message_replaces_the_one_before_it() {
            let mut client = MessageClient::new("replace");

            client.show(|message| message.bytes(b"first"));
            client.show(|message| message.bytes(b"second"));

            assert_eq!(
                client
                    .shown()
                    .as_deref(),
                Some(&b"second"[..])
            );
            assert_eq!(client.screen_references(), 1);
        }

        /// A zero delay leaves the existing key policy unchanged, ignoring the newly
        /// supplied `ignore_keys` value. This fresh client starts with keys enabled.
        #[test]
        fn a_message_that_never_expires_still_accepts_keys() {
            let mut client = MessageClient::new("ignore-keys");

            unsafe { status_message_set(client.pointer(), 0, 0, 1, 0, |message| message.bytes(b"stays")) };

            assert_eq!(unsafe { (*client.pointer()).message_ignore_keys }, 0);
        }

        /// `no_freeze` is the one caller-selected part of the terminal state: the
        /// cursor is hidden either way, but the pane under the message keeps running
        /// visibly.
        #[test]
        fn a_message_can_leave_the_terminal_unfrozen() {
            let mut client = MessageClient::new("no-freeze");

            unsafe { status_message_set(client.pointer(), 0, 0, 0, 1, |message| message.bytes(b"live")) };

            assert!(
                !client
                    .tty_flags()
                    .contains(TtyFlags::FREEZE)
            );
            assert!(
                client
                    .tty_flags()
                    .contains(TtyFlags::NO_CURSOR)
            );
        }

        /// The server log names the client the message was shown to.
        #[test]
        fn a_shown_message_is_recorded_against_its_client() {
            let mut client = MessageClient::new("named");

            client.show(|message| message.bytes(b"hello"));

            assert_eq!(client.logged(), vec![b"named message: hello".to_vec()]);
        }

        /// A message with no client to show it to is only recorded, under the prefix
        /// the fixed C path used.
        #[test]
        fn a_message_without_a_client_is_only_recorded() {
            let log = unsafe { MessageLog::new(1000, 0) };

            unsafe { status_message_set(ptr::null_mut(), 0, 0, 0, 0, |message| message.bytes(b"no client")) };

            assert_eq!(log.stored(), vec![(b"message: no client".to_vec(), 0)],);
        }

        /// Bytes the child's message carries. The length is odd and unusual so no
        /// unrelated allocation in the child matches the message reservation.
        const MESSAGE_SIZE: usize = 6143;

        const CHILD_ENV: &str = "SOMA_STATUS_MESSAGE_ALLOC_FAILURE_CHILD";
        const CHILD_TEST: &str = "ui::status::tests::status_message::allocation_failure_child";
        const LOG_PREFIX: &str = "tmux-status-message-allocation-";
        const PROCEEDED: &str = "proceeded";

        /// Building the message is the first of the two allocations that replaced
        /// `xvasprintf`, and it reports what `xvasprintf` reported.
        #[test]
        fn message_allocation_failure_exits_like_fatal() {
            prove_fatal("status-message", MESSAGE_SIZE, "fatal: Cannot allocate memory: xvasprintf");
        }

        /// The second: the assembled bytes are copied into an independent
        /// NUL-terminated buffer, which is the one the client goes on to own.
        #[test]
        fn nul_buffer_allocation_failure_exits_like_fatal() {
            prove_fatal("status-message-nul", MESSAGE_SIZE + 1, "fatal: Cannot allocate memory: xvasprintf");
        }

        /// Negative control: the same child and the same payload with only the refused
        /// reservation removed, so the fatal exits above are attributable to the
        /// injected failure rather than to the payload or the harness.
        #[test]
        fn showing_a_message_succeeds_without_the_injected_failure() {
            let run_root = new_run_root("status-message-control");

            let output = run_child(&run_root, CHILD_ENV, CHILD_TEST, MESSAGE_SIZE, None);
            let log = child_log(&run_root, LOG_PREFIX);

            assert_eq!(
                output
                    .status
                    .code(),
                Some(0),
                "control child did not finish normally: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            assert!(
                !log.contains("fatal:"),
                "control child reported a fatal without an injected failure:\n{log}",
            );
            assert!(
                run_root
                    .join(PROCEEDED)
                    .is_file(),
                "control child never recorded its message",
            );

            std::fs::remove_dir_all(&run_root).expect("failed to clean the message allocation directory");
        }

        fn prove_fatal(case: &str, fail_size: usize, expected_fatal: &str) {
            let run_root = new_run_root(case);
            let preload = compile_interposer(&run_root);

            let output = run_child(&run_root, CHILD_ENV, CHILD_TEST, fail_size, Some(&preload));
            let log = child_log(&run_root, LOG_PREFIX);

            assert_eq!(
                output
                    .status
                    .code(),
                Some(1),
                "{case} refused allocation did not exit like fatal: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            let child_stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                !child_stderr.contains("memory allocation of"),
                "{case} aborted in the allocator instead of exiting like fatal:\n{child_stderr}",
            );
            assert_timestamped_fatal(&log, expected_fatal);
            assert!(
                !run_root
                    .join(PROCEEDED)
                    .exists(),
                "{case} recorded a message after a refused allocation",
            );

            std::fs::remove_dir_all(&run_root).expect("failed to clean the message allocation directory");
        }

        /// The child shows one large message to no client, which is the shortest path
        /// through both message allocations.
        #[test]
        fn allocation_failure_child() {
            if std::env::var_os(CHILD_ENV).is_none() {
                return;
            }
            // `fatal` reports to the log file rather than to a standard stream.
            unsafe {
                log_add_level();
                log_open(c"status-message-allocation".as_ptr());
            }

            let log = unsafe { MessageLog::new(1000, 0) };

            // The payload is built with spare capacity, before arming, so neither its
            // own buffer nor its length can be confused with the reservations under
            // test.
            let mut text = Vec::with_capacity(2 * MESSAGE_SIZE);
            text.resize(MESSAGE_SIZE, b'x');

            arm_interposer();
            unsafe { status_message_set(ptr::null_mut(), 0, 0, 0, 0, |message| message.bytes(&text)) };

            let mut expected = b"message: ".to_vec();
            expected.extend_from_slice(&text);
            assert_eq!(log.stored(), vec![(expected, 0)], "the message did not reach the server log",);
            std::fs::write(PROCEEDED, b"1").expect("failed to record message allocation progress");
        }
    }
}

unsafe fn status_message_escape(mut s: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char {
    let mut cp: *const ::core::ffi::c_char = ptr::null();
    let mut out: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut p: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut n: usize = 0;
    cp = s;
    while *cp != 0 {
        if *cp == b'#' as i8 {
            n += 1;
        }
        cp = cp.offset(1);
    }
    out = xmalloc(strlen(s) + n + 1) as *mut ::core::ffi::c_char;
    p = out;
    cp = s;
    while *cp != 0 {
        if *cp == b'#' as i8 {
            let c2rust_fresh0 = p;
            p = p.offset(1);
            *c2rust_fresh0 = '#' as ::core::ffi::c_char;
        }
        let c2rust_fresh1 = p;
        p = p.offset(1);
        *c2rust_fresh1 = *cp;
        cp = cp.offset(1);
    }
    *p = '\0' as ::core::ffi::c_char;
    return out;
}
/// Shows one message on a client's status line, replacing whatever it was
/// showing.
///
/// `c` may be null: a message with no client to show it to is only recorded in
/// the server log, which is what a command run without a client produces.
///
/// `delay` is how long the message stays, in milliseconds. `-1` asks the
/// session's `display-time`. A zero delay does not arm a new deadline or update
/// `message_ignore_keys`; any earlier deadline and key policy remain in effect.
pub(crate) unsafe fn status_message_set(
    c: *mut client,
    mut delay: i32,
    ignore_styles: i32,
    ignore_keys: i32,
    no_freeze: i32,
    build: impl FnOnce(&mut ByteWriter),
) {
    let text = build_c_string_or_fatal(build);
    log_debug(
        b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"status_message_set\0".as_ptr() as *const ::core::ffi::c_char,
        text.as_ptr(),
    );
    if c.is_null() {
        server_add_message(|message| {
            message.bytes(b"message: ");
            message.bytes(text.as_bytes());
        });
        return;
    }

    status_message_clear(c);
    status_push_screen(c);
    server_add_message(|message| {
        message.c_str((*c).name);
        message.bytes(b" message: ");
        message.bytes(text.as_bytes());
    });
    (*c).message_string = Some(OpaqueCString::new(text));

    if delay == -1 {
        let client = &*c;
        let session = &*client.session;
        delay = options_get_number(
            session.options,
            b"display-time\0"
                .as_ptr()
                .cast(),
        ) as i32;
    }
    if delay > 0 {
        status_arm_deadline(c, DeadlineKind::ClientMessage, Duration::from_millis(delay as u64));
    }
    if delay != 0 {
        (*c).message_ignore_keys = ignore_keys;
    }
    (*c).message_ignore_styles = ignore_styles;
    if no_freeze == 0 {
        (*c).tty
            .flags |= TtyFlags::FREEZE;
    }
    (*c).tty
        .flags |= TtyFlags::NO_CURSOR;
    (*c).flags |= CLIENT_REDRAWSTATUS as u64;
}

/// Stops showing a message and releases it. Doing this to a client that has no
/// message must stay free, because every key press reaches it.
pub(crate) unsafe fn status_message_clear(c: *mut client) {
    if (*c)
        .message_string
        .take()
        .is_none()
    {
        return;
    }
    // A prompt is still using the frozen terminal it shares with the message.
    if (*c)
        .prompt
        .is_null()
    {
        (*c).tty
            .flags &= !(TtyFlags::NO_CURSOR | TtyFlags::FREEZE);
    }
    (*c).flags |= CLIENT_ALLREDRAWFLAGS as u64;
    status_pop_screen(c);
}
unsafe fn status_message_area(mut c: *mut client, mut area_x: *mut u32, mut area_w: *mut u32) {
    let mut s: *mut session = (*c).session;
    let mut sy: *mut Style = ptr::null_mut();
    let mut w: u32 = 0;
    sy = options_string_to_style(
        (*s).options,
        b"message-style\0".as_ptr() as *const ::core::ffi::c_char,
        ptr::null_mut(),
    );
    if let Some(width) = sy
        .as_ref()
        .and_then(|sy| sy.width)
    {
        if (*sy).width_percentage {
            // Wraps like C: both terminal width and a style percentage are external u32 values.
            w = (*c)
                .tty
                .width
                .wrapping_mul(width)
                / 100;
        } else {
            w = width;
        }
    } else {
        w = (*c)
            .tty
            .width;
    }
    if w == 0
        || w > (*c)
            .tty
            .width
    {
        w = (*c)
            .tty
            .width;
    }
    if !sy.is_null() {
        match (*sy).align {
            Align::Centre | Align::AbsoluteCentre => {
                *area_x = ((*c)
                    .tty
                    .width
                    - w)
                    / 2;
            }
            Align::Right => {
                *area_x = (*c)
                    .tty
                    .width
                    - w;
            }
            _ => {
                *area_x = 0;
            }
        }
    } else {
        *area_x = 0;
    }
    *area_w = w;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn status_message_redraw(mut c: *mut client) -> i32 {
    let mut sl: *mut status_line = &raw mut (*c).status;
    let mut ctx: ScreenWriter = ScreenWriter::default();
    let mut s: *mut session = (*c).session;
    let mut old_screen: Screen = Screen::default();
    let mut lines: u32 = 0;
    let mut messageline: u32 = 0;
    let mut ax: u32 = 0;
    let mut aw: u32 = 0;
    let mut gc: Cell = Cell::default();
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut msgfmt: *const ::core::ffi::c_char = ptr::null();
    let mut expanded: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut msg: *mut ::core::ffi::c_char = ptr::null_mut();
    if (*c)
        .tty
        .width
        == 0
        || (*c)
            .tty
            .height
            == 0
    {
        return 0;
    }
    // Moved out: `screen_init` below overwrites the active screen unread.
    old_screen = ptr::read((*sl).active);
    lines = status_line_size(c);
    if lines <= 1 {
        lines = 1;
    }
    screen_init(
        (*sl).active,
        (*c).tty
            .width,
        lines,
        0,
    );
    messageline = status_prompt_line_at(c);
    if messageline > lines - 1 {
        messageline = lines - 1;
    }
    status_message_area(c, &raw mut ax, &raw mut aw);
    ft = format_create_defaults(
        (*c).core_handle
            .expect("client missing core handle"),
        ptr::null_mut(),
        c,
        ptr::null_mut(),
        ptr::null_mut(),
        ptr::null_mut(),
    );
    style_apply(&raw mut gc, (*s).options, b"message-style\0".as_ptr() as *const ::core::ffi::c_char, ft);
    // Only reached through the status redraw path, which tests for a message
    // first; a client without one draws its status line instead.
    let message = (*c)
        .message_string
        .as_ref()
        .expect("status message redraw without a message");
    if (*c).message_ignore_styles != 0 {
        msg = status_message_escape(message.as_ptr());
        format_add(ft, b"message\0".as_ptr() as *const ::core::ffi::c_char, |formatted| formatted.c_str(msg));
        free(msg as *mut ::core::ffi::c_void);
    } else {
        format_add(ft, b"message\0".as_ptr() as *const ::core::ffi::c_char, |formatted| {
            formatted.c_str(message.as_ptr())
        });
    }
    format_add(ft, b"command_prompt\0".as_ptr() as *const ::core::ffi::c_char, |formatted| {
        write!(formatted, "{}", 0)
    });
    msgfmt = options_get_string((*s).options, b"message-format\0".as_ptr() as *const ::core::ffi::c_char);
    expanded = format_expand_time(ft, msgfmt);
    format_free(ft);
    ctx = ScreenWriter::start((*sl).active);
    screen_write_fast_copy(
        &raw mut ctx,
        &raw mut (*sl).screen,
        0,
        0,
        (*c).tty
            .width,
        lines,
    );
    screen_write_cursormove(&raw mut ctx, Some(ax), Some(messageline), false);
    format_draw(&raw mut ctx, &raw mut gc, aw, expanded, ptr::null_mut(), 0);
    ctx.finish();
    free(expanded as *mut ::core::ffi::c_void);
    let active_screen = &*(*sl).active;
    if grid_compare(active_screen.grid, old_screen.grid) == 0 {
        screen_free(&raw mut old_screen);
        return 0;
    }
    screen_free(&raw mut old_screen);
    return 1;
}
unsafe fn status_prompt_accept(
    _item: *mut cmdq_item,
    c: *mut client,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    if !(*c)
        .prompt
        .is_null()
    {
        status_prompt_key(c, Key::from_char('y'), ptr::null_mut());
    }
    return Ok(CmdFlow::Normal);
}
/// Installs a prompt and runs its cleanup before releasing the prompt fields.
pub unsafe fn status_prompt_set(
    mut c: *mut client,
    mut fs: *const cmd_find_state,
    mut msg: *const ::core::ffi::c_char,
    mut input: *const ::core::ffi::c_char,
    mut inputcb: status_prompt_input_cb,
    on_free: Option<Box<dyn FnOnce()>>,
    mut flags: i32,
    mut prompt_type_0: prompt_type,
) {
    let mut pd: prompt_create_data = prompt_create_data {
        core: (*c)
            .core_handle
            .expect("client missing core handle"),
        fs: ptr::null(),
        prompt: ptr::null(),
        input: ptr::null(),
        r#type: prompt_type::PROMPT_TYPE_COMMAND,
        flags: 0,
        style: Cell::ZEROED,
        command_style: Cell::ZEROED,
        style_str: ptr::null(),
        command_style_str: ptr::null(),
        cstyle: CursorStyle::Default,
        command_cstyle: CursorStyle::Default,
        ccolour: Colour::Basic(AnsiColour::Black),
        command_ccolour: Colour::Basic(AnsiColour::Black),
        cmode: ScreenMode::empty(),
        command_cmode: ScreenMode::empty(),
        message_format: ptr::null(),
        keys: 0,
        word_separators: ptr::null(),
        callbacks: None,
    };
    server_client_clear_overlay(c);
    status_message_clear(c);
    status_prompt_clear(c);
    status_push_screen(c);
    prompt_set_options(&raw mut pd, (*c).session);
    pd.fs = fs;
    pd.prompt = msg;
    pd.input = input;
    pd.r#type = prompt_type_0;
    pd.flags = flags;
    pd.callbacks = Some(PromptCallbacks {
        input: Box::new(move |s, key| inputcb(c, s, key)),
        on_free,
    });
    (*c).prompt = prompt_create(&mut pd);
    if !flags & PROMPT_INCREMENTAL != 0 && !flags & PROMPT_NOFREEZE != 0 {
        (*c).tty
            .flags |= TtyFlags::FREEZE;
    }
    (*c).flags |= CLIENT_REDRAWSTATUS as u64;
    prompt_incremental_start((*c).prompt);
    if flags & PROMPT_SINGLE != 0 && flags & PROMPT_ACCEPT != 0 {
        cmdq_append(
            c,
            cmdq_get_callback1(
                b"status_prompt_accept\0".as_ptr() as *const ::core::ffi::c_char,
                move |item, io| status_prompt_accept(item, c, io),
            ),
        );
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn status_prompt_clear(mut c: *mut client) {
    if (*c)
        .prompt
        .is_null()
    {
        return;
    }
    prompt_free((*c).prompt);
    (*c).prompt = ptr::null_mut();
    (*c).tty
        .flags &= !(TtyFlags::NO_CURSOR | TtyFlags::FREEZE);
    (*c).flags |= CLIENT_ALLREDRAWFLAGS as u64;
    status_pop_screen(c);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn status_prompt_update(
    mut c: *mut client,
    mut msg: *const ::core::ffi::c_char,
    mut input: *const ::core::ffi::c_char,
) {
    if (*c)
        .prompt
        .is_null()
    {
        return;
    }
    prompt_update((*c).prompt, msg, input);
    (*c).flags |= CLIENT_REDRAWSTATUS as u64;
}
unsafe fn status_prompt_screen_line(mut c: *mut client) -> u32 {
    let mut tty: *mut tty = &raw mut (*c).tty;
    let mut n: u32 = 0;
    let client = &*c;
    let session = &*client.session;
    if options_get_number(
        session.options,
        b"status-position\0"
            .as_ptr()
            .cast(),
    ) == 0
    {
        return status_prompt_line_at(c);
    }
    n = status_line_size(c) - status_prompt_line_at(c);
    if n <= (*tty).height {
        return (*tty).height - n;
    }
    // C uses an off-screen UINT_MAX when a zero-height tty has no last line.
    return (*tty)
        .height
        .wrapping_sub(1);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn status_prompt_redraw(mut c: *mut client) -> i32 {
    let mut sl: *mut status_line = &raw mut (*c).status;
    let mut ctx: ScreenWriter = ScreenWriter::default();
    let mut old_screen: Screen = Screen::default();
    let mut pdd: prompt_draw_data = prompt_draw_data {
        ctx: ptr::null_mut(),
        cursor_x: ptr::null_mut(),
        area_x: 0,
        area_width: 0,
        prompt_line: 0,
    };
    let mut lines: u32 = 0;
    let mut ax: u32 = 0;
    let mut aw: u32 = 0;
    let mut promptline: u32 = 0;
    if (*c)
        .tty
        .width
        == 0
        || (*c)
            .tty
            .height
            == 0
    {
        return 0;
    }
    // Moved out: `screen_init` below overwrites the active screen unread.
    old_screen = ptr::read((*sl).active);
    lines = status_line_size(c);
    if lines <= 1 {
        lines = 1;
    }
    screen_init(
        (*sl).active,
        (*c).tty
            .width,
        lines,
        0,
    );
    promptline = status_prompt_line_at(c);
    if promptline > lines - 1 {
        promptline = lines - 1;
    }
    status_message_area(c, &raw mut ax, &raw mut aw);
    ctx = ScreenWriter::start((*sl).active);
    screen_write_fast_copy(
        &raw mut ctx,
        &raw mut (*sl).screen,
        0,
        0,
        (*c).tty
            .width,
        lines,
    );
    pdd.ctx = &raw mut ctx;
    pdd.area_x = ax;
    pdd.area_width = aw;
    pdd.prompt_line = promptline;
    pdd.cursor_x = &raw mut (*sl).prompt_cx;
    prompt_draw((*c).prompt, &raw mut pdd);
    ctx.finish();
    let active_screen = &*(*sl).active;
    if grid_compare(active_screen.grid, old_screen.grid) == 0 {
        screen_free(&raw mut old_screen);
        return 0;
    }
    screen_free(&raw mut old_screen);
    return 1;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn status_prompt_cursor(mut c: *mut client, mut cx: *mut u32, mut cy: *mut u32) {
    *cy = status_prompt_screen_line(c);
    *cx = (*c)
        .status
        .prompt_cx;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn status_prompt_key(
    mut c: *mut client,
    mut key: Key,
    mut m: *mut MouseEvent,
) -> prompt_key_result {
    let mut result: prompt_key_result = prompt_key_result::PROMPT_KEY_NOT_HANDLED;
    let mut ax: u32 = 0;
    let mut aw: u32 = 0;
    let mut redraw: i32 = 0;
    if key.is_mouse() {
        if m.is_null()
            || (*m).button & MOUSE_MASK_BUTTONS as u32 != MOUSE_BUTTON_1 as u32
            || (*m).button & MOUSE_MASK_DRAG as u32 != 0
            || (*m).button & MOUSE_MASK_BUTTONS as u32 == 3
            || (*m).y != status_prompt_screen_line(c)
        {
            return prompt_key_result::PROMPT_KEY_NOT_HANDLED;
        }
        status_message_area(c, &raw mut ax, &raw mut aw);
        result = prompt_mouse((*c).prompt, (*m).x, ax, aw, &raw mut redraw);
    } else {
        result = prompt_key((*c).prompt, key, &raw mut redraw);
    }
    if redraw != 0
        && !(*c)
            .prompt
            .is_null()
    {
        (*c).flags |= CLIENT_REDRAWSTATUS as u64;
    }
    if !(*c)
        .prompt
        .is_null()
        && prompt_closed((*c).prompt) != 0
    {
        status_prompt_clear(c);
    }
    return result;
}
