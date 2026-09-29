use crate::app::core::{CoreHandle, CoreState};
use crate::app::log::LogBytes;
use crate::app::server::server_add_message;
use crate::app::server::server_clients;
pub use crate::app::server_client::Client;
use crate::app::server_client::server_client_clear_overlay;
pub use crate::command::cmd_find::FindState;
use crate::command::cmd_queue::{QueueItemId, cmdq_get_callback};
use crate::format::FormatTree;
use crate::format::draw::format_draw;
use crate::mux::model::ClientKey;
pub use crate::mux::session::Session;
use crate::platform::bytes::{ByteWriter, try_build_bytes, try_build_c_string};
use crate::runtime::deadline::{DeadlineKind, DeadlineOwner, DueDeadline};
use crate::terminal::colour::{AnsiColour, Colour};
pub use crate::terminal::grid::Cell;
use crate::terminal::screen::ScreenMode;
pub use crate::terminal::screen::{CursorStyle, Screen};
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::screen_write::{screen_write_cursormove, screen_write_fast_copy, screen_write_putc};
use crate::terminal::style::{Align, style_apply};
pub use crate::terminal::style::{StyleLine, StyleRange};
use crate::terminal::tty::TtyFlags;
use crate::terminal::tty_keys::MouseEvent;
use crate::ui::prompt::{
    PromptCallbacks, prompt_closed, prompt_create, prompt_draw, prompt_incremental_start, prompt_key,
    prompt_mouse, prompt_set_options, prompt_update,
};
pub use crate::ui::prompt::{PromptCreateOptions, PromptDrawContext, PromptKeyResult, PromptKind, PromptResult};
use bstr::BString;
use std::ptr;
use std::time::Duration;
use tokio::time::Instant;

use crate::command::cmd::{CmdFlow, CmdResult};

pub use crate::config::key_string::Key;
use crate::config::options::{OptionOwner, number as option_number, string as option_string};
#[repr(C)]
pub struct StatusLine {
    pub screen: Screen,
    pub active: *mut Screen,
    pub references: i32,
    pub prompt_cx: u32,
    pub style: Cell,
    pub entries: [StyleLine; 5],
}

/// Repeated status or pane input keeps its typed capture until prompt teardown.
pub type StatusPromptInputCallback =
    Box<dyn FnMut(*mut Client, *const ::core::ffi::c_char, PromptKeyResult) -> PromptResult>;
pub const MOUSE_MASK_BUTTONS: i32 = 195;
pub const MOUSE_MASK_DRAG: i32 = 32;
pub const MOUSE_BUTTON_1: i32 = 0;
pub const PROMPT_SINGLE: i32 = 1;
pub const PROMPT_INCREMENTAL: i32 = 4;
pub const PROMPT_ACCEPT: i32 = 0x20;
pub const PROMPT_NOFREEZE: i32 = 0x100;

pub const FORMAT_STATUS: i32 = 1;
pub const FORMAT_FORCE: i32 = 2;
pub const FORMAT_NONE: i32 = 0;
fn status_client_deadline(client: &Client) -> (CoreHandle, DeadlineOwner) {
    let core = client
        .core_handle
        .expect("client missing core handle");
    let key = client
        .model_key
        .expect("client missing model key");
    (core, DeadlineOwner::Client(key))
}

fn status_arm_deadline(client: &Client, kind: DeadlineKind, after: Duration) {
    let (core, owner) = status_client_deadline(client);
    let order = match kind {
        DeadlineKind::ClientStatus => client.status_deadline_order,
        DeadlineKind::ClientMessage => client.message_deadline_order,
        _ => panic!("unexpected status deadline kind: {:?}", kind),
    }
    .expect("client missing status deadline order");
    // SAFETY: the client owns a live core registration while its deadline orders exist.
    unsafe {
        core.try_arm(owner, kind, order, Instant::now() + after)
            .unwrap_or_else(|_| crate::fatalx!("status deadline registration failed"));
    }
}

unsafe fn status_timer_due(c: *mut Client) {
    let mut s: *mut Session = (*c).session();
    if s.is_null() {
        return;
    }
    if (*c)
        .message_string
        .is_none()
        && (*c)
            .prompt
            .is_none()
    {
        (*c).flags
            .insert(crate::app::server_client::ClientFlags::REDRAW_STATUS);
    }
    let (core, _) = status_client_deadline(&*c);
    let interval = option_number(core.state(), (*s).option_owner(), b"status-interval");
    if interval != 0 {
        status_arm_deadline(&*c, DeadlineKind::ClientStatus, Duration::from_secs(interval as u64));
    }
    crate::log_debug!("client {:p}, status interval {}", c, interval as i32);
}
pub unsafe fn status_timer_start(mut c: *mut Client) {
    let mut s: *mut Session = (*c).session();
    let (core, owner) = status_client_deadline(&*c);
    core.disarm(owner, DeadlineKind::ClientStatus);
    if !s.is_null() {
        if option_number(core.state(), (*s).option_owner(), b"status") != 0 {
            status_timer_due(c);
        }
    }
}

pub(crate) unsafe fn status_handle_deadline(c: *mut Client, due: DueDeadline) {
    let (_, owner) = status_client_deadline(&*c);
    assert_eq!(due.owner, owner, "status deadline owner changed");
    match due.kind {
        DeadlineKind::ClientStatus => status_timer_due(c),
        DeadlineKind::ClientMessage => status_message_clear(c),
        _ => panic!("unexpected status deadline kind: {:?}", due.kind),
    }
}
pub unsafe fn status_timer_start_all() {
    for c in server_clients!(snapshot) {
        status_timer_start(c);
    }
}
pub unsafe fn status_update_cache(mut s: *mut Session) {
    let session = &*s;
    let options = session
        .model()
        .state()
        .options(session.option_owner());
    (*s).statuslines = options.number(b"status") as u32;
    if (*s).statuslines == 0 {
        (*s).statusat = -1;
    } else if options.number(b"status-position") == 0 {
        (*s).statusat = 0;
    } else {
        (*s).statusat = 1;
    };
}
fn status_bottom_line(height: u32, lines: u32) -> i32 {
    // A terminal size reply may report fewer rows than the configured status lines.
    height.wrapping_sub(lines) as i32
}

pub unsafe fn status_at_line(mut c: *mut Client) -> i32 {
    let mut s: *mut Session = (*c).session();
    if (*c)
        .flags
        .intersects(
            crate::app::server_client::ClientFlags::STATUS_OFF | crate::app::server_client::ClientFlags::CONTROL,
        )
    {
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
pub unsafe fn status_line_size(mut c: *mut Client) -> u32 {
    let mut s: *mut Session = (*c).session();
    if (*c)
        .flags
        .intersects(
            crate::app::server_client::ClientFlags::STATUS_OFF | crate::app::server_client::ClientFlags::CONTROL,
        )
    {
        return 0;
    }
    if s.is_null() {
        let state = crate::app::core::current_core().state();
        return option_number(state, OptionOwner::GlobalSession, b"status") as u32;
    }
    return (*s).statuslines;
}
pub unsafe fn status_prompt_line_at(mut c: *mut Client) -> u32 {
    let mut s: *mut Session = (*c).session();
    let mut line: u32 = 0;
    let mut lines: u32 = 0;
    lines = status_line_size(c);
    if lines == 0 {
        return 0;
    }
    let (core, _) = status_client_deadline(&*c);
    line = option_number(core.state(), (*s).option_owner(), b"message-line") as u32;
    if line >= lines {
        return lines - 1;
    }
    return line;
}
/// Copies the matching range so a later status redraw cannot invalidate it.
pub unsafe fn status_get_range(c: *mut Client, column: u32, row: u32) -> Option<StyleRange> {
    let status_line = &(*c).status;
    let entry = status_line
        .entries
        .get(row as usize)?;
    entry
        .ranges
        .get_range(column)
        .copied()
}
unsafe fn status_push_screen(mut c: *mut Client) {
    let mut sl: *mut StatusLine = &raw mut (*c).status;
    if (*sl).active == &raw mut (*sl).screen {
        (*sl).active = Box::into_raw(Box::new(Screen::default()));
        (&mut *(*sl).active).init(
            (*c).tty
                .width,
            status_line_size(c),
            0,
        );
    }
    (*sl).references += 1;
}
unsafe fn status_pop_screen(mut c: *mut Client) {
    let mut sl: *mut StatusLine = &raw mut (*c).status;
    (*sl).references -= 1;
    if (*sl).references == 0 {
        (&mut *(*sl).active).free();
        drop(Box::from_raw((*sl).active));
        (*sl).active = &raw mut (*sl).screen;
    }
}
pub unsafe fn status_init(mut c: *mut Client) {
    let mut sl: *mut StatusLine = &raw mut (*c).status;
    let entries = ptr::addr_of_mut!((*sl).entries).cast::<StyleLine>();
    for index in 0..5 {
        let entry = entries.add(index);
        // The containing client starts uninitialized, so establish the owned field before borrowing it.
        entry.write(StyleLine::default());
    }
    (*sl)
        .screen
        .init(
            (*c).tty
                .width,
            1,
            0,
        );
    (*sl).active = &raw mut (*sl).screen;
}
pub unsafe fn status_free(mut c: *mut Client) {
    let mut sl: *mut StatusLine = &raw mut (*c).status;
    // Reset rather than drop in place: the client's owner drops these fields
    // again when it frees the client.
    for entry in &mut (*sl).entries {
        *entry = StyleLine::default();
    }
    if (*sl).active != &raw mut (*sl).screen {
        (&mut *(*sl).active).free();
        drop(Box::from_raw((*sl).active));
    }
    (*sl)
        .screen
        .free();
}
pub unsafe fn status_redraw(mut c: *mut Client) -> i32 {
    let mut sl: *mut StatusLine = &raw mut (*c).status;
    let mut sle: *mut StyleLine = ptr::null_mut();
    let mut s: *mut Session = (*c).session();
    let mut ctx;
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
    crate::log_debug!("status_redraw enter");
    if (*sl).active != &raw mut (*sl).screen {
        crate::fatalx!("not the active screen");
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
    if (*c)
        .flags
        .intersects(crate::app::server_client::ClientFlags::STATUS_FORCE)
    {
        flags |= FORMAT_FORCE;
    }
    let core = (*c)
        .core_handle
        .expect("client missing core handle");
    let mut ft = FormatTree::new(core, c, None, FORMAT_NONE, flags);
    ft.defaults(c, ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
    style_apply(
        &mut gc,
        core.state()
            .options((*s).option_owner()),
        b"status-style\0".as_ptr() as *const ::core::ffi::c_char,
        ptr::from_mut(&mut *ft),
    );
    // Colour options still hold the C encoding. Read them before borrowing the store for the format array.
    let fg = Colour::try_from(option_number(core.state(), (*s).option_owner(), b"status-fg") as i32)
        .expect("colour options hold encoded colours");
    if !fg.is_default_or_terminal() {
        gc.foreground = fg;
    }
    let bg = Colour::try_from(option_number(core.state(), (*s).option_owner(), b"status-bg") as i32)
        .expect("colour options hold encoded colours");
    if !bg.is_default_or_terminal() {
        gc.background = bg;
    }
    if gc != (*sl).style {
        force = 1;
        (*sl).style = gc;
    }
    let status_line = &*sl;
    let status_screen = &status_line.screen;
    let status_grid = status_screen.grid();
    if status_grid.width != width || status_grid.height != lines {
        (*sl)
            .screen
            .resize(width, lines, false);
        force = 1;
        changed = force;
    }
    ctx = ScreenWriter::start(&mut (*sl).screen);
    let status_formats = core
        .state()
        .options((*s).option_owner())
        .with_entry(b"status-format", |entry| {
            entry.map(|entry| {
                (0..lines)
                    .map(|line| {
                        entry
                            .array_item_at(line)
                            .map(|item| item.string())
                    })
                    .collect::<Vec<_>>()
            })
        });
    let Some(status_formats) = status_formats else {
        let cells = width as usize * lines as usize;
        for _ in 0..cells {
            screen_write_putc(&mut ctx, &raw mut gc, b' ');
        }
        ctx.finish();
        drop(ft);
        crate::log_debug!("status_redraw exit: force={}, changed={}", force, changed);
        return (force != 0 || changed != 0) as i32;
    };
    {
        i = 0;
        while i < lines {
            screen_write_cursormove(&mut ctx, Some(0), Some(i), false);
            let value = &status_formats[i as usize];
            if value.is_none() {
                n = 0;
                while n < width {
                    screen_write_putc(&mut ctx, &raw mut gc, b' ');
                    n += 1;
                }
            } else {
                sle = (&raw mut (*sl).entries as *mut StyleLine).offset(i as isize);
                let value = value
                    .as_ref()
                    .expect("checked array item")
                    .as_slice();
                let expanded = ft.expand_time(value);
                let unchanged = (*sle)
                    .expanded
                    .as_ref()
                    == Some(&expanded);
                if force != 0 || !unchanged {
                    changed = 1;
                    n = 0;
                    while n < width {
                        screen_write_putc(&mut ctx, &raw mut gc, b' ');
                        n += 1;
                    }
                    screen_write_cursormove(&mut ctx, Some(0), Some(i), false);
                    let ranges = &mut (*sle).ranges;
                    ranges.clear();
                    format_draw(&mut ctx, &gc, width, &expanded, Some(ranges), false);
                    (*sle).expanded = Some(expanded);
                }
            }
            i += 1;
        }
    }
    ctx.finish();
    drop(ft);
    crate::log_debug!("status_redraw exit: force={}, changed={}", force, changed);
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

        use std::ffi::CStr;
        use std::mem::MaybeUninit;

        use crate::app::log::{log_add_level, log_open};
        use crate::app::server::tests::message::MessageLog;
        use crate::config::options::{OptionDef, OptionStore};
        use crate::platform::alloc_failure_harness::{
            arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root, run_child,
        };
        use crate::terminal::tty::Tty;

        use super::super::*;

        /// Gives one option its table default in an already-created set.
        fn default_option(set: &mut OptionStore, name: &CStr) {
            let definition = OptionDef::find(name.to_bytes()).unwrap_or_else(|| panic!("{name:?} is not known"));
            set.set_default(definition);
        }

        /// The options the status line reads beyond the message log's own.
        ///
        /// `status` decides how tall the pushed message screen is, and it is read from
        /// the session options because this client has no session; `extended-keys` is
        /// read by every screen this creates.
        struct StatusOptions;

        impl StatusOptions {
            unsafe fn install() -> Self {
                let core = crate::app::core::current_core();
                let state = core.state();
                {
                    let mut options = state
                        .global_session_options()
                        .borrow_mut();
                    default_option(&mut options, c"status");
                }
                {
                    let mut options = state
                        .global_options()
                        .borrow_mut();
                    default_option(&mut options, c"extended-keys");
                }
                Self
            }
        }

        /// A client that can show a message, and the process-wide state showing one
        /// reads. Dropping it tears the client down the way the server does, which is
        /// also where a message the test left behind has to be released.
        struct MessageClient {
            storage: Box<MaybeUninit<Client>>,
            _status_options: StatusOptions,
            log: MessageLog,
        }

        impl MessageClient {
            fn new(name: &str) -> Self {
                let log = unsafe { MessageLog::new(1000, 0) };
                let status_options = unsafe { StatusOptions::install() };

                let mut storage = Box::<MaybeUninit<Client>>::new(MaybeUninit::new(Client::empty()));
                unsafe {
                    let c = storage.as_mut_ptr();
                    ptr::addr_of_mut!((*c).tty).write(Tty::new());
                    ptr::addr_of_mut!((*c).message_string).write(None);
                    ptr::addr_of_mut!((*c).name).write(Some(BString::from(name)));
                    (*c).fd = -1;
                    status_init(c);
                }

                Self {
                    storage,
                    _status_options: status_options,
                    log,
                }
            }

            fn pointer(&mut self) -> *mut Client {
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
                .map(|message| message.to_vec())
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
                    (*c).name = None;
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

            assert!(!unsafe { (*client.pointer()).message_ignore_keys });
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

        /// The second: the assembled bytes are copied into the independent
        /// buffer the client goes on to own.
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
            log_add_level();
            log_open(b"status-message-allocation");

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

fn status_message_escape(message: &[u8]) -> bstr::BString {
    let escaped = try_build_bytes(|escaped| {
        for &byte in message {
            if byte == b'#' {
                escaped.bytes(b"#");
            }
            escaped.bytes(&[byte]);
        }
    })
    .unwrap_or_else(|_| crate::fatal!(nix::errno::Errno::ENOMEM, "xvasprintf"));
    bstr::BString::new(escaped)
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
    c: *mut Client,
    mut delay: i32,
    ignore_styles: i32,
    ignore_keys: i32,
    no_freeze: i32,
    build: impl FnOnce(&mut ByteWriter),
) {
    let mut text =
        try_build_c_string(build).unwrap_or_else(|_| crate::fatal!(nix::errno::Errno::ENOMEM, "xvasprintf"));
    text.pop();
    let text = BString::from(text);
    crate::log_debug!("status_message_set: {}", LogBytes(&text));
    if c.is_null() {
        server_add_message(|message| {
            message.bytes(b"message: ");
            message.bytes(&text);
        });
        return;
    }

    status_message_clear(c);
    status_push_screen(c);
    server_add_message(|message| {
        message.bytes((*c).name());
        message.bytes(b" message: ");
        message.bytes(&text);
    });
    (*c).message_string = Some(text);

    if delay == -1 {
        let client = &*c;
        let session = &*client.session();
        let (core, _) = status_client_deadline(client);
        delay = option_number(core.state(), session.option_owner(), b"display-time") as i32;
    }
    if delay > 0 {
        status_arm_deadline(&*c, DeadlineKind::ClientMessage, Duration::from_millis(delay as u64));
    }
    if delay != 0 {
        (*c).message_ignore_keys = ignore_keys != 0;
    }
    (*c).message_ignore_styles = ignore_styles != 0;
    if no_freeze == 0 {
        (*c).tty
            .flags |= TtyFlags::FREEZE;
    }
    (*c).tty
        .flags |= TtyFlags::NO_CURSOR;
    (*c).flags
        .insert(crate::app::server_client::ClientFlags::REDRAW_STATUS);
}

/// Stops showing a message and releases it. Doing this to a client that has no
/// message must stay free, because every key press reaches it.
pub(crate) unsafe fn status_message_clear(c: *mut Client) {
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
        .is_none()
    {
        (*c).tty
            .flags &= !(TtyFlags::NO_CURSOR | TtyFlags::FREEZE);
    }
    (*c).flags
        .insert(crate::app::server_client::ClientFlags::ALL_REDRAW);
    status_pop_screen(c);
}
unsafe fn status_message_area(mut c: *mut Client, mut area_x: *mut u32, mut area_w: *mut u32) {
    let mut s: *mut Session = (*c).session();
    let mut w: u32 = 0;
    let core = (*c)
        .core_handle
        .expect("client missing core handle");
    let style = core
        .state()
        .options((*s).option_owner())
        .style(b"message-style", None);
    if let Some((width, width_percentage)) = style.and_then(|style| {
        style
            .width
            .map(|width| (width, style.width_percentage))
    }) {
        if width_percentage {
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
    if let Some(style) = style {
        match style.align {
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
pub unsafe fn status_message_redraw(mut c: *mut Client) -> i32 {
    let mut sl: *mut StatusLine = &raw mut (*c).status;
    let mut ctx;
    let mut s: *mut Session = (*c).session();
    let mut old_screen: Screen = Screen::default();
    let mut lines: u32 = 0;
    let mut messageline: u32 = 0;
    let mut ax: u32 = 0;
    let mut aw: u32 = 0;
    let mut gc: Cell = Cell::default();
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
    // Take the old screen out so `Screen::init` below only replaces an empty one.
    old_screen = std::mem::take(&mut *(*sl).active);
    lines = status_line_size(c);
    if lines <= 1 {
        lines = 1;
    }
    (&mut *(*sl).active).init(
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
    let core = (*c)
        .core_handle
        .expect("client missing core handle");
    let mut ft = FormatTree::new_with_defaults(core, None, c, ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
    style_apply(
        &mut gc,
        core.state()
            .options((*s).option_owner()),
        b"message-style\0".as_ptr() as *const ::core::ffi::c_char,
        ptr::from_mut(&mut *ft),
    );
    // Only reached through the status redraw path, which tests for a message
    // first; a client without one draws its status line instead.
    let message = (*c)
        .message_string
        .as_ref()
        .expect("status message redraw without a message");
    if (*c).message_ignore_styles {
        let escaped = status_message_escape(message);
        ft.add(b"message", |formatted| formatted.bytes(&escaped));
    } else {
        // SAFETY: the format tree is exclusively used by this redraw.
        ft.add(b"message", |formatted| formatted.bytes(message));
    }
    ft.add(b"command_prompt", |formatted| write!(formatted, "{}", 0));
    let (core, _) = status_client_deadline(&*c);
    let message_format = option_string(core.state(), (*s).option_owner(), b"message-format");
    let expanded = ft.expand_time(&message_format);
    drop(ft);
    ctx = ScreenWriter::start(&mut *(*sl).active);
    screen_write_fast_copy(
        &mut ctx,
        &raw mut (*sl).screen,
        0,
        0,
        (*c).tty
            .width,
        lines,
    );
    screen_write_cursormove(&mut ctx, Some(ax), Some(messageline), false);
    format_draw(&mut ctx, &gc, aw, &expanded, None, false);
    ctx.finish();
    let active_screen = &*(*sl).active;
    if active_screen
        .grid()
        .has_same_cells(old_screen.grid())
    {
        old_screen.free();
        return 0;
    }
    old_screen.free();
    return 1;
}
unsafe fn status_prompt_accept(
    _item: QueueItemId,
    c: *mut Client,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    if let Some(client_key) = (*c).model_key {
        io.core()
            .handle_status_prompt_key(client_key, Key::from_char('y'), ptr::null_mut());
    }
    return Ok(CmdFlow::Normal);
}
impl CoreState {
    /// Installs a prompt and runs its cleanup before releasing the prompt fields.
    pub(crate) unsafe fn set_status_prompt(
        &self,
        client_key: ClientKey,
        mut fs: *const FindState,
        mut msg: *const ::core::ffi::c_char,
        mut input: *const ::core::ffi::c_char,
        mut inputcb: StatusPromptInputCallback,
        on_free: Option<Box<dyn FnOnce()>>,
        mut flags: i32,
        mut prompt_type_0: PromptKind,
    ) {
        let core = self;
        let Some(mut c) = core.with_registry_mut(|registry| {
            registry
                .client_mut(client_key)
                .map(ptr::from_mut)
        }) else {
            if let Some(on_free) = on_free {
                on_free();
            }
            return;
        };
        let mut pd: PromptCreateOptions = PromptCreateOptions {
            core: core.handle(),
            fs: ptr::null(),
            prompt: ptr::null(),
            input: ptr::null(),
            r#type: PromptKind::PROMPT_TYPE_COMMAND,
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
        core.clear_status_prompt(client_key);
        let Some(client) = core.with_registry_mut(|registry| {
            registry
                .client_mut(client_key)
                .map(ptr::from_mut)
        }) else {
            if let Some(on_free) = on_free {
                on_free();
            }
            return;
        };
        c = client;
        status_push_screen(c);
        prompt_set_options(&raw mut pd, (*c).session());
        pd.fs = fs;
        pd.prompt = msg;
        pd.input = input;
        pd.r#type = prompt_type_0;
        pd.flags = flags;
        let callback_core = core.handle();
        pd.callbacks = Some(PromptCallbacks {
            input: Some(Box::new(move |s, key| {
                let client = callback_core.with_registry(|registry| {
                    registry
                        .client_mut(client_key)
                        .map(ptr::from_mut)
                });
                let Some(client) = client else {
                    return PromptResult::PROMPT_CLOSE;
                };
                inputcb(client, s, key)
            })),
            on_free,
        });
        let prompt = Box::from_raw(prompt_create(&mut pd));
        let prompt = core.with_registry_mut(|registry| {
            let client = registry
                .client_mut(client_key)
                .expect("client disappeared while installing its prompt");
            client.prompt = Some(prompt);
            if !flags & PROMPT_INCREMENTAL != 0 && !flags & PROMPT_NOFREEZE != 0 {
                client
                    .tty
                    .flags |= TtyFlags::FREEZE;
            }
            client
                .flags
                .insert(crate::app::server_client::ClientFlags::REDRAW_STATUS);
            client
                .prompt_mut()
                .map(ptr::from_mut)
        });
        if let Some(prompt) = prompt {
            prompt_incremental_start(prompt);
        }
        if flags & PROMPT_SINGLE != 0 && flags & PROMPT_ACCEPT != 0 {
            let callback = cmdq_get_callback(c"status_prompt_accept".as_ptr(), move |item, io| {
                let client = io
                    .core()
                    .with_registry_mut(|registry| {
                        registry
                            .client_mut(client_key)
                            .map(ptr::from_mut)
                    });
                let Some(client) = client else {
                    return Ok(CmdFlow::Normal);
                };
                status_prompt_accept(item, client, io)
            });
            if let Some(client) = core.with_registry_mut(|registry| {
                registry
                    .client_mut(client_key)
                    .map(ptr::from_mut)
            }) {
                core.append(client, callback);
            }
        }
    }

    /// Removes a status prompt, running its free callback outside the client borrow.
    pub(crate) unsafe fn clear_status_prompt(&self, client_key: ClientKey) {
        let core = self;
        let prompt = core.with_registry_mut(|registry| {
            registry
                .client_mut(client_key)
                .and_then(|client| {
                    client
                        .prompt
                        .take()
                })
        });
        let Some(prompt) = prompt else {
            return;
        };
        drop(prompt);
        let Some(c) = core.with_registry_mut(|registry| {
            registry
                .client_mut(client_key)
                .map(ptr::from_mut)
        }) else {
            return;
        };
        (*c).tty
            .flags &= !(TtyFlags::NO_CURSOR | TtyFlags::FREEZE);
        (*c).flags
            .insert(crate::app::server_client::ClientFlags::ALL_REDRAW);
        status_pop_screen(c);
    }

    /// Updates a status prompt, then rechecks the client before scheduling redraw.
    pub(crate) unsafe fn update_status_prompt(
        &self,
        client_key: ClientKey,
        mut msg: *const ::core::ffi::c_char,
        mut input: *const ::core::ffi::c_char,
    ) {
        let core = self;
        let prompt = core.with_registry_mut(|registry| {
            registry
                .client_mut(client_key)
                .and_then(Client::prompt_mut)
                .map(ptr::from_mut)
        });
        let Some(prompt) = prompt else {
            return;
        };
        prompt_update(prompt, msg, input);
        core.with_registry_mut(|registry| {
            if let Some(client) = registry.client_mut(client_key) {
                client
                    .flags
                    .insert(crate::app::server_client::ClientFlags::REDRAW_STATUS);
            }
        });
    }
}
unsafe fn status_prompt_screen_line(c: *mut Client) -> u32 {
    // Copy before the option lookup reborrows the client through its pointer.
    let height = (*c)
        .tty
        .height;
    let client = &*c;
    let session = &*client.session();
    let (core, _) = status_client_deadline(client);
    if option_number(core.state(), session.option_owner(), b"status-position") == 0 {
        return status_prompt_line_at(c);
    }
    let n = status_line_size(c) - status_prompt_line_at(c);
    if n <= height {
        return height - n;
    }
    // C uses an off-screen UINT_MAX when a zero-height tty has no last line.
    height.wrapping_sub(1)
}
impl CoreState {
    /// Draws an owned prompt outside the client registry borrow and restores it by key.
    pub(crate) unsafe fn redraw_status_prompt(&self, client_key: ClientKey) -> i32 {
        let core = self;
        let Some(c) = core.with_registry_mut(|registry| {
            registry
                .client_mut(client_key)
                .map(ptr::from_mut)
        }) else {
            return 0;
        };
        let mut sl: *mut StatusLine = &raw mut (*c).status;
        let mut ctx;
        let mut old_screen: Screen = Screen::default();
        let mut pdd = PromptDrawContext {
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
        let prompt = core.with_registry_mut(|registry| {
            let client = registry.client_mut(client_key)?;
            client
                .prompt
                .take()
        });
        let Some(mut prompt) = prompt else {
            return 0;
        };
        // Take the old screen out so `Screen::init` below only replaces an empty one.
        old_screen = std::mem::take(&mut *(*sl).active);
        lines = status_line_size(c);
        if lines <= 1 {
            lines = 1;
        }
        (&mut *(*sl).active).init(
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
        ctx = ScreenWriter::start(&mut *(*sl).active);
        screen_write_fast_copy(
            &mut ctx,
            &raw mut (*sl).screen,
            0,
            0,
            (*c).tty
                .width,
            lines,
        );
        pdd.area_x = ax;
        pdd.area_width = aw;
        pdd.prompt_line = promptline;
        pdd.cursor_x = &raw mut (*sl).prompt_cx;
        prompt_draw(ptr::from_mut(prompt.as_mut()), &mut ctx, &raw mut pdd);
        ctx.finish();
        let mut prompt = Some(prompt);
        core.with_registry_mut(|registry| {
            let Some(client) = registry.client_mut(client_key) else {
                return;
            };
            if client
                .prompt
                .is_none()
            {
                client.prompt = prompt.take();
            }
        });
        drop(prompt);
        let active_screen = &*(*sl).active;
        if active_screen
            .grid()
            .has_same_cells(old_screen.grid())
        {
            old_screen.free();
            return 0;
        }
        old_screen.free();
        return 1;
    }
}
pub unsafe fn status_prompt_cursor(mut c: *mut Client, mut cx: *mut u32, mut cy: *mut u32) {
    *cy = status_prompt_screen_line(c);
    *cx = (*c)
        .status
        .prompt_cx;
}
impl CoreState {
    /// Handles one prompt key and rechecks prompt identity after callbacks return.
    pub(crate) unsafe fn handle_status_prompt_key(
        &self,
        client_key: ClientKey,
        mut key: Key,
        mut m: *mut MouseEvent,
    ) -> PromptKeyResult {
        let core = self;
        let mut result: PromptKeyResult = PromptKeyResult::PROMPT_KEY_NOT_HANDLED;
        let mut ax: u32 = 0;
        let mut aw: u32 = 0;
        let mut redraw: i32 = 0;
        let Some(c) = core.with_registry_mut(|registry| {
            registry
                .client_mut(client_key)
                .map(ptr::from_mut)
        }) else {
            return result;
        };
        let prompt = core.with_registry_mut(|registry| {
            registry
                .client_mut(client_key)
                .and_then(Client::prompt_mut)
                .map(ptr::from_mut)
        });
        let Some(prompt) = prompt else {
            return result;
        };
        if key.is_mouse() {
            if m.is_null()
                || (*m).button & MOUSE_MASK_BUTTONS as u32 != MOUSE_BUTTON_1 as u32
                || (*m).button & MOUSE_MASK_DRAG as u32 != 0
                || (*m).button & MOUSE_MASK_BUTTONS as u32 == 3
                || (*m).y != status_prompt_screen_line(c)
            {
                return PromptKeyResult::PROMPT_KEY_NOT_HANDLED;
            }
            status_message_area(c, &raw mut ax, &raw mut aw);
            result = prompt_mouse(prompt, (*m).x, ax, aw, &raw mut redraw);
        } else {
            result = prompt_key(prompt, key, &raw mut redraw);
        }
        let current_prompt = core.with_registry_mut(|registry| {
            let client = registry.client_mut(client_key)?;
            if redraw != 0
                && client
                    .prompt
                    .is_some()
            {
                client
                    .flags
                    .insert(crate::app::server_client::ClientFlags::REDRAW_STATUS);
            }
            client
                .prompt_mut()
                .map(ptr::from_mut)
        });
        if current_prompt == Some(prompt) && prompt_closed(prompt) != 0 {
            core.clear_status_prompt(client_key);
        }
        return result;
    }
}
