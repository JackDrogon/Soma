pub use crate::app::server_client::{client, key_event, mouse_event};
use crate::app::server_client::{server_client_handle_key, server_client_update_theme_colours};
use crate::events::events_fire_client;
use crate::platform::libc_bindings::__b64_pton;
use crate::runtime::deadline::DeadlineKind;
use crate::terminal::grid::{utf8_char, utf8_data};
pub use crate::terminal::tty::tty;
pub use crate::terminal::tty::tty_code_code;
use crate::terminal::tty::{tty_arm_deadline, tty_cancel_deadline};
use crate::terminal::tty::{tty_invalidate, tty_set_size, tty_update_features};
use crate::terminal::tty_features::{tty_default_features, tty_parse_client_features};
use crate::terminal::tty_term::tty_term_string;
use crate::terminal::utf8::utf8_state;

use crate::config::key_string::{c0_control, key_code_special};
pub use crate::config::key_string::{key_code, key_code_type};
pub use crate::config::options::options;
pub use crate::mux::session::session;
pub use crate::mux::window::window;
use crate::terminal::input::input_request_reply;
pub use crate::terminal::input::{
    input_request_clipboard_data, input_request_palette_data, input_request_type,
};

use crate::config::options::options_array_get_index;
pub use crate::config::options::options_entry;
pub use crate::config::options::options_value;

unsafe extern "C" {
    unsafe fn xmalloc(_: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xcalloc(_: size_t, _: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xstrdup(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    static mut global_options: *mut options;
    unsafe fn paste_add(_: *const ::core::ffi::c_char, _: *mut ::core::ffi::c_char, _: size_t);
    unsafe fn options_get(_: *mut options, _: *const ::core::ffi::c_char) -> *mut options_entry;
    unsafe fn options_get_number(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_longlong;
    unsafe fn key_string_lookup_key(
        _: key_code,
        _: ::core::ffi::c_int,
    ) -> *const ::core::ffi::c_char;
    unsafe fn colour_tostring(_: ::core::ffi::c_int) -> *const ::core::ffi::c_char;
    unsafe fn colour_parseX11(_: *const ::core::ffi::c_char) -> ::core::ffi::c_int;
    unsafe fn window_update_focus(_: *mut window);
    unsafe fn session_theme_changed(_: *mut session);
    unsafe fn utf8_fromwc(wc: wchar_t, _: *mut utf8_data) -> utf8_state;
    unsafe fn utf8_from_data(_: *const utf8_data, _: *mut utf8_char) -> utf8_state;
    unsafe fn utf8_open(_: *mut utf8_data, _: u_char) -> utf8_state;
    unsafe fn utf8_append(_: *mut utf8_data, _: u_char) -> utf8_state;
    unsafe fn log_get_level() -> ::core::ffi::c_int;
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
}
pub use crate::platform::libc_bindings::CTypeMask as C2Rust_Unnamed;
use crate::platform::libc_bindings::{
    __ctype_b_loc, free, memcmp, memcpy, sscanf, strcspn, strlcpy, strlen, strncmp, strsep, strtol,
    strtoul,
};
pub use crate::platform::libc_bindings::{cc_t, size_t, u_char, u_int, uint64_t, wchar_t};
#[derive(Copy, Clone)]
#[repr(C)]
pub struct tty_key {
    pub ch: ::core::ffi::c_char,
    pub key: key_code,
    pub left: *mut tty_key,
    pub right: *mut tty_key,
    pub next: *mut tty_key,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct tty_default_key_code {
    pub code: tty_code_code,
    pub key: key_code,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct tty_default_key_raw {
    pub string: *const ::core::ffi::c_char,
    pub key: key_code,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct tty_default_key_xterm {
    pub template: *const ::core::ffi::c_char,
    pub key: key_code,
}
pub use crate::platform::libc_bindings::{_POSIX_VDISABLE, VERASE};
pub const EV_TIMEOUT: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const KEYC_META: ::core::ffi::c_ulonglong = 0x100000000000 as ::core::ffi::c_ulonglong;
pub const KEYC_CTRL: ::core::ffi::c_ulonglong = 0x200000000000 as ::core::ffi::c_ulonglong;
pub const KEYC_SHIFT: ::core::ffi::c_ulonglong = 0x400000000000 as ::core::ffi::c_ulonglong;
pub const KEYC_KEYPAD: ::core::ffi::c_ulonglong = 0x2000000000000 as ::core::ffi::c_ulonglong;
pub const KEYC_CURSOR: ::core::ffi::c_ulonglong = 0x4000000000000 as ::core::ffi::c_ulonglong;
pub const KEYC_IMPLIED_META: ::core::ffi::c_ulonglong = 0x8000000000000 as ::core::ffi::c_ulonglong;
pub const KEYC_MASK_TYPE: ::core::ffi::c_ulonglong = 0xff00000000 as ::core::ffi::c_ulonglong;
pub const KEYC_MASK_MODIFIERS: ::core::ffi::c_ulonglong =
    0xff0000000000 as ::core::ffi::c_ulonglong;
pub const KEYC_MASK_KEY: ::core::ffi::c_ulonglong = 0xffffffffff as ::core::ffi::c_ulonglong;
pub const KEYC_NUSER: ::core::ffi::c_int = 1000 as ::core::ffi::c_int;
pub const MOUSE_PARAM_BTN_OFF: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const MOUSE_PARAM_POS_OFF: ::core::ffi::c_int = 0x21 as ::core::ffi::c_int;
pub const MOUSE_MASK_BUTTONS: ::core::ffi::c_int = 195 as ::core::ffi::c_int;
pub const MOUSE_WHEEL_UP: ::core::ffi::c_int = 64 as ::core::ffi::c_int;
pub const MOUSE_WHEEL_DOWN: ::core::ffi::c_int = 65 as ::core::ffi::c_int;
pub const TTY_TIMER: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const TTY_OSC52QUERY: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const TTY_HAVEDA: ::core::ffi::c_int = 0x100 as ::core::ffi::c_int;
pub const TTY_HAVEXDA: ::core::ffi::c_int = 0x200 as ::core::ffi::c_int;
pub const TTY_HAVEDA2: ::core::ffi::c_int = 0x800 as ::core::ffi::c_int;
pub const TTY_WINSIZEQUERY: ::core::ffi::c_int = 0x1000 as ::core::ffi::c_int;
pub const TTY_WAITFG: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const TTY_WAITBG: ::core::ffi::c_int = 0x4000 as ::core::ffi::c_int;
pub const TTY_BRACKETPASTE: ::core::ffi::c_int = 0x8000 as ::core::ffi::c_int;
pub const TTY_HAVESYNC: ::core::ffi::c_int = 0x10000 as ::core::ffi::c_int;
pub const TTY_ALL_REQUEST_FLAGS: ::core::ffi::c_int =
    TTY_HAVEDA | TTY_HAVEDA2 | TTY_HAVEXDA | TTY_HAVESYNC;
pub const CLIENT_FOCUSED: ::core::ffi::c_int = 0x8000 as ::core::ffi::c_int;
static mut tty_default_raw_keys: [tty_default_key_raw; 102] = [
    tty_default_key_raw {
        string: b"\x1BO[\0".as_ptr() as *const ::core::ffi::c_char,
        key: '\u{1b}' as key_code,
    },
    tty_default_key_raw {
        string: b"\x1BOo\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_KP_SLASH.0 as key_code | KEYC_KEYPAD,
    },
    tty_default_key_raw {
        string: b"\x1BOj\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_KP_STAR.0 as key_code | KEYC_KEYPAD,
    },
    tty_default_key_raw {
        string: b"\x1BOm\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_KP_MINUS.0 as key_code | KEYC_KEYPAD,
    },
    tty_default_key_raw {
        string: b"\x1BOw\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_KP_SEVEN.0 as key_code | KEYC_KEYPAD,
    },
    tty_default_key_raw {
        string: b"\x1BOx\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_KP_EIGHT.0 as key_code | KEYC_KEYPAD,
    },
    tty_default_key_raw {
        string: b"\x1BOy\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_KP_NINE.0 as key_code | KEYC_KEYPAD,
    },
    tty_default_key_raw {
        string: b"\x1BOk\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_KP_PLUS.0 as key_code | KEYC_KEYPAD,
    },
    tty_default_key_raw {
        string: b"\x1BOt\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_KP_FOUR.0 as key_code | KEYC_KEYPAD,
    },
    tty_default_key_raw {
        string: b"\x1BOu\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_KP_FIVE.0 as key_code | KEYC_KEYPAD,
    },
    tty_default_key_raw {
        string: b"\x1BOv\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_KP_SIX.0 as key_code | KEYC_KEYPAD,
    },
    tty_default_key_raw {
        string: b"\x1BOq\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_KP_ONE.0 as key_code | KEYC_KEYPAD,
    },
    tty_default_key_raw {
        string: b"\x1BOr\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_KP_TWO.0 as key_code | KEYC_KEYPAD,
    },
    tty_default_key_raw {
        string: b"\x1BOs\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_KP_THREE.0 as key_code | KEYC_KEYPAD,
    },
    tty_default_key_raw {
        string: b"\x1BOM\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_KP_ENTER.0 as key_code | KEYC_KEYPAD,
    },
    tty_default_key_raw {
        string: b"\x1BOp\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_KP_ZERO.0 as key_code | KEYC_KEYPAD,
    },
    tty_default_key_raw {
        string: b"\x1BOn\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_KP_PERIOD.0 as key_code | KEYC_KEYPAD,
    },
    tty_default_key_raw {
        string: b"\x1BOA\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_UP.0 as key_code | KEYC_CURSOR,
    },
    tty_default_key_raw {
        string: b"\x1BOB\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_DOWN.0 as key_code | KEYC_CURSOR,
    },
    tty_default_key_raw {
        string: b"\x1BOC\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_RIGHT.0 as key_code | KEYC_CURSOR,
    },
    tty_default_key_raw {
        string: b"\x1BOD\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_LEFT.0 as key_code | KEYC_CURSOR,
    },
    tty_default_key_raw {
        string: b"\x1B[A\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_UP.0 as key_code | KEYC_CURSOR,
    },
    tty_default_key_raw {
        string: b"\x1B[B\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_DOWN.0 as key_code | KEYC_CURSOR,
    },
    tty_default_key_raw {
        string: b"\x1B[C\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_RIGHT.0 as key_code | KEYC_CURSOR,
    },
    tty_default_key_raw {
        string: b"\x1B[D\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_LEFT.0 as key_code | KEYC_CURSOR,
    },
    tty_default_key_raw {
        string: b"\x1B\x1BOA\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_UP.0 as key_code | KEYC_CURSOR | KEYC_META,
    },
    tty_default_key_raw {
        string: b"\x1B\x1BOB\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_DOWN.0 as key_code | KEYC_CURSOR | KEYC_META,
    },
    tty_default_key_raw {
        string: b"\x1B\x1BOC\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_RIGHT.0 as key_code | KEYC_CURSOR | KEYC_META,
    },
    tty_default_key_raw {
        string: b"\x1B\x1BOD\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_LEFT.0 as key_code | KEYC_CURSOR | KEYC_META,
    },
    tty_default_key_raw {
        string: b"\x1B\x1B[A\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_UP.0 as key_code | KEYC_CURSOR | KEYC_META,
    },
    tty_default_key_raw {
        string: b"\x1B\x1B[B\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_DOWN.0 as key_code | KEYC_CURSOR | KEYC_META,
    },
    tty_default_key_raw {
        string: b"\x1B\x1B[C\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_RIGHT.0 as key_code | KEYC_CURSOR | KEYC_META,
    },
    tty_default_key_raw {
        string: b"\x1B\x1B[D\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_LEFT.0 as key_code | KEYC_CURSOR | KEYC_META,
    },
    tty_default_key_raw {
        string: b"\x1BOH\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_HOME.0 as key_code,
    },
    tty_default_key_raw {
        string: b"\x1BOF\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_END.0 as key_code,
    },
    tty_default_key_raw {
        string: b"\x1B\x1BOH\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_HOME.0 as key_code | KEYC_META | KEYC_IMPLIED_META,
    },
    tty_default_key_raw {
        string: b"\x1B\x1BOF\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_END.0 as key_code | KEYC_META | KEYC_IMPLIED_META,
    },
    tty_default_key_raw {
        string: b"\x1B[H\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_HOME.0 as key_code,
    },
    tty_default_key_raw {
        string: b"\x1B[F\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_END.0 as key_code,
    },
    tty_default_key_raw {
        string: b"\x1B\x1B[H\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_HOME.0 as key_code | KEYC_META | KEYC_IMPLIED_META,
    },
    tty_default_key_raw {
        string: b"\x1B\x1B[F\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_END.0 as key_code | KEYC_META | KEYC_IMPLIED_META,
    },
    tty_default_key_raw {
        string: b"\x1BOa\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_UP.0 as key_code | KEYC_CTRL,
    },
    tty_default_key_raw {
        string: b"\x1BOb\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_DOWN.0 as key_code | KEYC_CTRL,
    },
    tty_default_key_raw {
        string: b"\x1BOc\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_RIGHT.0 as key_code | KEYC_CTRL,
    },
    tty_default_key_raw {
        string: b"\x1BOd\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_LEFT.0 as key_code | KEYC_CTRL,
    },
    tty_default_key_raw {
        string: b"\x1B[a\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_UP.0 as key_code | KEYC_SHIFT,
    },
    tty_default_key_raw {
        string: b"\x1B[b\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_DOWN.0 as key_code | KEYC_SHIFT,
    },
    tty_default_key_raw {
        string: b"\x1B[c\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_RIGHT.0 as key_code | KEYC_SHIFT,
    },
    tty_default_key_raw {
        string: b"\x1B[d\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_LEFT.0 as key_code | KEYC_SHIFT,
    },
    tty_default_key_raw {
        string: b"\x1B[11~\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F1.0 as key_code,
    },
    tty_default_key_raw {
        string: b"\x1B[12~\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F2.0 as key_code,
    },
    tty_default_key_raw {
        string: b"\x1B[13~\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F3.0 as key_code,
    },
    tty_default_key_raw {
        string: b"\x1B[14~\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F4.0 as key_code,
    },
    tty_default_key_raw {
        string: b"\x1B[15~\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F5.0 as key_code,
    },
    tty_default_key_raw {
        string: b"\x1B[17~\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F6.0 as key_code,
    },
    tty_default_key_raw {
        string: b"\x1B[18~\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F7.0 as key_code,
    },
    tty_default_key_raw {
        string: b"\x1B[19~\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F8.0 as key_code,
    },
    tty_default_key_raw {
        string: b"\x1B[20~\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F9.0 as key_code,
    },
    tty_default_key_raw {
        string: b"\x1B[21~\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F10.0 as key_code,
    },
    tty_default_key_raw {
        string: b"\x1B[23~\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F1.0 as key_code | KEYC_SHIFT,
    },
    tty_default_key_raw {
        string: b"\x1B[24~\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F2.0 as key_code | KEYC_SHIFT,
    },
    tty_default_key_raw {
        string: b"\x1B[25~\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F3.0 as key_code | KEYC_SHIFT,
    },
    tty_default_key_raw {
        string: b"\x1B[26~\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F4.0 as key_code | KEYC_SHIFT,
    },
    tty_default_key_raw {
        string: b"\x1B[28~\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F5.0 as key_code | KEYC_SHIFT,
    },
    tty_default_key_raw {
        string: b"\x1B[29~\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F6.0 as key_code | KEYC_SHIFT,
    },
    tty_default_key_raw {
        string: b"\x1B[31~\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F7.0 as key_code | KEYC_SHIFT,
    },
    tty_default_key_raw {
        string: b"\x1B[32~\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F8.0 as key_code | KEYC_SHIFT,
    },
    tty_default_key_raw {
        string: b"\x1B[33~\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F9.0 as key_code | KEYC_SHIFT,
    },
    tty_default_key_raw {
        string: b"\x1B[34~\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F10.0 as key_code | KEYC_SHIFT,
    },
    tty_default_key_raw {
        string: b"\x1B[23$\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F11.0 as key_code | KEYC_SHIFT,
    },
    tty_default_key_raw {
        string: b"\x1B[24$\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F12.0 as key_code | KEYC_SHIFT,
    },
    tty_default_key_raw {
        string: b"\x1B[11^\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F1.0 as key_code | KEYC_CTRL,
    },
    tty_default_key_raw {
        string: b"\x1B[12^\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F2.0 as key_code | KEYC_CTRL,
    },
    tty_default_key_raw {
        string: b"\x1B[13^\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F3.0 as key_code | KEYC_CTRL,
    },
    tty_default_key_raw {
        string: b"\x1B[14^\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F4.0 as key_code | KEYC_CTRL,
    },
    tty_default_key_raw {
        string: b"\x1B[15^\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F5.0 as key_code | KEYC_CTRL,
    },
    tty_default_key_raw {
        string: b"\x1B[17^\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F6.0 as key_code | KEYC_CTRL,
    },
    tty_default_key_raw {
        string: b"\x1B[18^\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F7.0 as key_code | KEYC_CTRL,
    },
    tty_default_key_raw {
        string: b"\x1B[19^\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F8.0 as key_code | KEYC_CTRL,
    },
    tty_default_key_raw {
        string: b"\x1B[20^\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F9.0 as key_code | KEYC_CTRL,
    },
    tty_default_key_raw {
        string: b"\x1B[21^\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F10.0 as key_code | KEYC_CTRL,
    },
    tty_default_key_raw {
        string: b"\x1B[23^\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F11.0 as key_code | KEYC_CTRL,
    },
    tty_default_key_raw {
        string: b"\x1B[24^\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F12.0 as key_code | KEYC_CTRL,
    },
    tty_default_key_raw {
        string: b"\x1B[11@\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F1.0 as key_code | KEYC_CTRL | KEYC_SHIFT,
    },
    tty_default_key_raw {
        string: b"\x1B[12@\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F2.0 as key_code | KEYC_CTRL | KEYC_SHIFT,
    },
    tty_default_key_raw {
        string: b"\x1B[13@\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F3.0 as key_code | KEYC_CTRL | KEYC_SHIFT,
    },
    tty_default_key_raw {
        string: b"\x1B[14@\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F4.0 as key_code | KEYC_CTRL | KEYC_SHIFT,
    },
    tty_default_key_raw {
        string: b"\x1B[15@\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F5.0 as key_code | KEYC_CTRL | KEYC_SHIFT,
    },
    tty_default_key_raw {
        string: b"\x1B[17@\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F6.0 as key_code | KEYC_CTRL | KEYC_SHIFT,
    },
    tty_default_key_raw {
        string: b"\x1B[18@\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F7.0 as key_code | KEYC_CTRL | KEYC_SHIFT,
    },
    tty_default_key_raw {
        string: b"\x1B[19@\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F8.0 as key_code | KEYC_CTRL | KEYC_SHIFT,
    },
    tty_default_key_raw {
        string: b"\x1B[20@\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F9.0 as key_code | KEYC_CTRL | KEYC_SHIFT,
    },
    tty_default_key_raw {
        string: b"\x1B[21@\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F10.0 as key_code | KEYC_CTRL | KEYC_SHIFT,
    },
    tty_default_key_raw {
        string: b"\x1B[23@\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F11.0 as key_code | KEYC_CTRL | KEYC_SHIFT,
    },
    tty_default_key_raw {
        string: b"\x1B[24@\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F12.0 as key_code | KEYC_CTRL | KEYC_SHIFT,
    },
    tty_default_key_raw {
        string: b"\x1B[I\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_FOCUS_IN.0 as key_code,
    },
    tty_default_key_raw {
        string: b"\x1B[O\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_FOCUS_OUT.0 as key_code,
    },
    tty_default_key_raw {
        string: b"\x1B[200~\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_PASTE_START.0 as key_code | KEYC_IMPLIED_META,
    },
    tty_default_key_raw {
        string: b"\x1B[201~\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_PASTE_END.0 as key_code | KEYC_IMPLIED_META,
    },
    tty_default_key_raw {
        string: b"\x1B[1;5Z\0".as_ptr() as *const ::core::ffi::c_char,
        key: '\t' as key_code | KEYC_CTRL | KEYC_SHIFT,
    },
    tty_default_key_raw {
        string: b"\x1B[?997;1n\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_REPORT_DARK_THEME.0 as key_code,
    },
    tty_default_key_raw {
        string: b"\x1B[?997;2n\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_REPORT_LIGHT_THEME.0 as key_code,
    },
];
static mut tty_default_xterm_keys: [tty_default_key_xterm; 30] = [
    tty_default_key_xterm {
        template: b"\x1B[1;_P\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F1.0 as key_code,
    },
    tty_default_key_xterm {
        template: b"\x1BO1;_P\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F1.0 as key_code,
    },
    tty_default_key_xterm {
        template: b"\x1BO_P\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F1.0 as key_code,
    },
    tty_default_key_xterm {
        template: b"\x1B[1;_Q\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F2.0 as key_code,
    },
    tty_default_key_xterm {
        template: b"\x1BO1;_Q\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F2.0 as key_code,
    },
    tty_default_key_xterm {
        template: b"\x1BO_Q\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F2.0 as key_code,
    },
    tty_default_key_xterm {
        template: b"\x1B[1;_R\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F3.0 as key_code,
    },
    tty_default_key_xterm {
        template: b"\x1BO1;_R\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F3.0 as key_code,
    },
    tty_default_key_xterm {
        template: b"\x1BO_R\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F3.0 as key_code,
    },
    tty_default_key_xterm {
        template: b"\x1B[1;_S\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F4.0 as key_code,
    },
    tty_default_key_xterm {
        template: b"\x1BO1;_S\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F4.0 as key_code,
    },
    tty_default_key_xterm {
        template: b"\x1BO_S\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F4.0 as key_code,
    },
    tty_default_key_xterm {
        template: b"\x1B[15;_~\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F5.0 as key_code,
    },
    tty_default_key_xterm {
        template: b"\x1B[17;_~\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F6.0 as key_code,
    },
    tty_default_key_xterm {
        template: b"\x1B[18;_~\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F7.0 as key_code,
    },
    tty_default_key_xterm {
        template: b"\x1B[19;_~\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F8.0 as key_code,
    },
    tty_default_key_xterm {
        template: b"\x1B[20;_~\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F9.0 as key_code,
    },
    tty_default_key_xterm {
        template: b"\x1B[21;_~\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F10.0 as key_code,
    },
    tty_default_key_xterm {
        template: b"\x1B[23;_~\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F11.0 as key_code,
    },
    tty_default_key_xterm {
        template: b"\x1B[24;_~\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_F12.0 as key_code,
    },
    tty_default_key_xterm {
        template: b"\x1B[1;_A\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_UP.0 as key_code,
    },
    tty_default_key_xterm {
        template: b"\x1B[1;_B\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_DOWN.0 as key_code,
    },
    tty_default_key_xterm {
        template: b"\x1B[1;_C\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_RIGHT.0 as key_code,
    },
    tty_default_key_xterm {
        template: b"\x1B[1;_D\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_LEFT.0 as key_code,
    },
    tty_default_key_xterm {
        template: b"\x1B[1;_H\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_HOME.0 as key_code,
    },
    tty_default_key_xterm {
        template: b"\x1B[1;_F\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_END.0 as key_code,
    },
    tty_default_key_xterm {
        template: b"\x1B[5;_~\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_PPAGE.0 as key_code,
    },
    tty_default_key_xterm {
        template: b"\x1B[6;_~\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_NPAGE.0 as key_code,
    },
    tty_default_key_xterm {
        template: b"\x1B[2;_~\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_IC.0 as key_code,
    },
    tty_default_key_xterm {
        template: b"\x1B[3;_~\0".as_ptr() as *const ::core::ffi::c_char,
        key: key_code_special::KEYC_DC.0 as key_code,
    },
];
static mut tty_default_xterm_modifiers: [key_code; 10] = [
    0 as key_code,
    0 as key_code,
    KEYC_SHIFT,
    KEYC_META | KEYC_IMPLIED_META,
    KEYC_SHIFT | KEYC_META | KEYC_IMPLIED_META,
    KEYC_CTRL,
    KEYC_SHIFT | KEYC_CTRL,
    KEYC_META | KEYC_IMPLIED_META | KEYC_CTRL,
    KEYC_SHIFT | KEYC_META | KEYC_IMPLIED_META | KEYC_CTRL,
    KEYC_META | KEYC_IMPLIED_META,
];
static mut tty_default_code_keys: [tty_default_key_code; 136] = [
    tty_default_key_code {
        code: tty_code_code::TTYC_KF1,
        key: key_code_special::KEYC_F1.0 as key_code,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF2,
        key: key_code_special::KEYC_F2.0 as key_code,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF3,
        key: key_code_special::KEYC_F3.0 as key_code,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF4,
        key: key_code_special::KEYC_F4.0 as key_code,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF5,
        key: key_code_special::KEYC_F5.0 as key_code,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF6,
        key: key_code_special::KEYC_F6.0 as key_code,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF7,
        key: key_code_special::KEYC_F7.0 as key_code,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF8,
        key: key_code_special::KEYC_F8.0 as key_code,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF9,
        key: key_code_special::KEYC_F9.0 as key_code,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF10,
        key: key_code_special::KEYC_F10.0 as key_code,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF11,
        key: key_code_special::KEYC_F11.0 as key_code,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF12,
        key: key_code_special::KEYC_F12.0 as key_code,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF13,
        key: key_code_special::KEYC_F1.0 as key_code | KEYC_SHIFT,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF14,
        key: key_code_special::KEYC_F2.0 as key_code | KEYC_SHIFT,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF15,
        key: key_code_special::KEYC_F3.0 as key_code | KEYC_SHIFT,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF16,
        key: key_code_special::KEYC_F4.0 as key_code | KEYC_SHIFT,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF17,
        key: key_code_special::KEYC_F5.0 as key_code | KEYC_SHIFT,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF18,
        key: key_code_special::KEYC_F6.0 as key_code | KEYC_SHIFT,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF19,
        key: key_code_special::KEYC_F7.0 as key_code | KEYC_SHIFT,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF20,
        key: key_code_special::KEYC_F8.0 as key_code | KEYC_SHIFT,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF21,
        key: key_code_special::KEYC_F9.0 as key_code | KEYC_SHIFT,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF22,
        key: key_code_special::KEYC_F10.0 as key_code | KEYC_SHIFT,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF23,
        key: key_code_special::KEYC_F11.0 as key_code | KEYC_SHIFT,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF24,
        key: key_code_special::KEYC_F12.0 as key_code | KEYC_SHIFT,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF25,
        key: key_code_special::KEYC_F1.0 as key_code | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF26,
        key: key_code_special::KEYC_F2.0 as key_code | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF27,
        key: key_code_special::KEYC_F3.0 as key_code | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF28,
        key: key_code_special::KEYC_F4.0 as key_code | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF29,
        key: key_code_special::KEYC_F5.0 as key_code | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF30,
        key: key_code_special::KEYC_F6.0 as key_code | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF31,
        key: key_code_special::KEYC_F7.0 as key_code | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF32,
        key: key_code_special::KEYC_F8.0 as key_code | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF33,
        key: key_code_special::KEYC_F9.0 as key_code | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF34,
        key: key_code_special::KEYC_F10.0 as key_code | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF35,
        key: key_code_special::KEYC_F11.0 as key_code | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF36,
        key: key_code_special::KEYC_F12.0 as key_code | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF37,
        key: key_code_special::KEYC_F1.0 as key_code | KEYC_SHIFT | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF38,
        key: key_code_special::KEYC_F2.0 as key_code | KEYC_SHIFT | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF39,
        key: key_code_special::KEYC_F3.0 as key_code | KEYC_SHIFT | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF40,
        key: key_code_special::KEYC_F4.0 as key_code | KEYC_SHIFT | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF41,
        key: key_code_special::KEYC_F5.0 as key_code | KEYC_SHIFT | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF42,
        key: key_code_special::KEYC_F6.0 as key_code | KEYC_SHIFT | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF43,
        key: key_code_special::KEYC_F7.0 as key_code | KEYC_SHIFT | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF44,
        key: key_code_special::KEYC_F8.0 as key_code | KEYC_SHIFT | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF45,
        key: key_code_special::KEYC_F9.0 as key_code | KEYC_SHIFT | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF46,
        key: key_code_special::KEYC_F10.0 as key_code | KEYC_SHIFT | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF47,
        key: key_code_special::KEYC_F11.0 as key_code | KEYC_SHIFT | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF48,
        key: key_code_special::KEYC_F12.0 as key_code | KEYC_SHIFT | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF49,
        key: key_code_special::KEYC_F1.0 as key_code | KEYC_META | KEYC_IMPLIED_META,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF50,
        key: key_code_special::KEYC_F2.0 as key_code | KEYC_META | KEYC_IMPLIED_META,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF51,
        key: key_code_special::KEYC_F3.0 as key_code | KEYC_META | KEYC_IMPLIED_META,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF52,
        key: key_code_special::KEYC_F4.0 as key_code | KEYC_META | KEYC_IMPLIED_META,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF53,
        key: key_code_special::KEYC_F5.0 as key_code | KEYC_META | KEYC_IMPLIED_META,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF54,
        key: key_code_special::KEYC_F6.0 as key_code | KEYC_META | KEYC_IMPLIED_META,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF55,
        key: key_code_special::KEYC_F7.0 as key_code | KEYC_META | KEYC_IMPLIED_META,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF56,
        key: key_code_special::KEYC_F8.0 as key_code | KEYC_META | KEYC_IMPLIED_META,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF57,
        key: key_code_special::KEYC_F9.0 as key_code | KEYC_META | KEYC_IMPLIED_META,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF58,
        key: key_code_special::KEYC_F10.0 as key_code | KEYC_META | KEYC_IMPLIED_META,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF59,
        key: key_code_special::KEYC_F11.0 as key_code | KEYC_META | KEYC_IMPLIED_META,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF60,
        key: key_code_special::KEYC_F12.0 as key_code | KEYC_META | KEYC_IMPLIED_META,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF61,
        key: key_code_special::KEYC_F1.0 as key_code | KEYC_META | KEYC_IMPLIED_META | KEYC_SHIFT,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF62,
        key: key_code_special::KEYC_F2.0 as key_code | KEYC_META | KEYC_IMPLIED_META | KEYC_SHIFT,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KF63,
        key: key_code_special::KEYC_F3.0 as key_code | KEYC_META | KEYC_IMPLIED_META | KEYC_SHIFT,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KICH1,
        key: key_code_special::KEYC_IC.0 as key_code,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KDCH1,
        key: key_code_special::KEYC_DC.0 as key_code,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KHOME,
        key: key_code_special::KEYC_HOME.0 as key_code,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KEND,
        key: key_code_special::KEYC_END.0 as key_code,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KNP,
        key: key_code_special::KEYC_NPAGE.0 as key_code,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KPP,
        key: key_code_special::KEYC_PPAGE.0 as key_code,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KCBT,
        key: key_code_special::KEYC_BTAB.0 as key_code,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KCUU1,
        key: key_code_special::KEYC_UP.0 as key_code | KEYC_CURSOR,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KCUD1,
        key: key_code_special::KEYC_DOWN.0 as key_code | KEYC_CURSOR,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KCUB1,
        key: key_code_special::KEYC_LEFT.0 as key_code | KEYC_CURSOR,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KCUF1,
        key: key_code_special::KEYC_RIGHT.0 as key_code | KEYC_CURSOR,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KDC2,
        key: key_code_special::KEYC_DC.0 as key_code | KEYC_SHIFT,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KDC3,
        key: key_code_special::KEYC_DC.0 as key_code | KEYC_META | KEYC_IMPLIED_META,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KDC4,
        key: key_code_special::KEYC_DC.0 as key_code | KEYC_SHIFT | KEYC_META | KEYC_IMPLIED_META,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KDC5,
        key: key_code_special::KEYC_DC.0 as key_code | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KDC6,
        key: key_code_special::KEYC_DC.0 as key_code | KEYC_SHIFT | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KDC7,
        key: key_code_special::KEYC_DC.0 as key_code | KEYC_META | KEYC_IMPLIED_META | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KIND,
        key: key_code_special::KEYC_DOWN.0 as key_code | KEYC_SHIFT,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KDN2,
        key: key_code_special::KEYC_DOWN.0 as key_code | KEYC_SHIFT,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KDN3,
        key: key_code_special::KEYC_DOWN.0 as key_code | KEYC_META | KEYC_IMPLIED_META,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KDN4,
        key: key_code_special::KEYC_DOWN.0 as key_code | KEYC_SHIFT | KEYC_META | KEYC_IMPLIED_META,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KDN5,
        key: key_code_special::KEYC_DOWN.0 as key_code | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KDN6,
        key: key_code_special::KEYC_DOWN.0 as key_code | KEYC_SHIFT | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KDN7,
        key: key_code_special::KEYC_DOWN.0 as key_code | KEYC_META | KEYC_IMPLIED_META | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KEND2,
        key: key_code_special::KEYC_END.0 as key_code | KEYC_SHIFT,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KEND3,
        key: key_code_special::KEYC_END.0 as key_code | KEYC_META | KEYC_IMPLIED_META,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KEND4,
        key: key_code_special::KEYC_END.0 as key_code | KEYC_SHIFT | KEYC_META | KEYC_IMPLIED_META,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KEND5,
        key: key_code_special::KEYC_END.0 as key_code | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KEND6,
        key: key_code_special::KEYC_END.0 as key_code | KEYC_SHIFT | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KEND7,
        key: key_code_special::KEYC_END.0 as key_code | KEYC_META | KEYC_IMPLIED_META | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KHOM2,
        key: key_code_special::KEYC_HOME.0 as key_code | KEYC_SHIFT,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KHOM3,
        key: key_code_special::KEYC_HOME.0 as key_code | KEYC_META | KEYC_IMPLIED_META,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KHOM4,
        key: key_code_special::KEYC_HOME.0 as key_code | KEYC_SHIFT | KEYC_META | KEYC_IMPLIED_META,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KHOM5,
        key: key_code_special::KEYC_HOME.0 as key_code | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KHOM6,
        key: key_code_special::KEYC_HOME.0 as key_code | KEYC_SHIFT | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KHOM7,
        key: key_code_special::KEYC_HOME.0 as key_code | KEYC_META | KEYC_IMPLIED_META | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KIC2,
        key: key_code_special::KEYC_IC.0 as key_code | KEYC_SHIFT,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KIC3,
        key: key_code_special::KEYC_IC.0 as key_code | KEYC_META | KEYC_IMPLIED_META,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KIC4,
        key: key_code_special::KEYC_IC.0 as key_code | KEYC_SHIFT | KEYC_META | KEYC_IMPLIED_META,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KIC5,
        key: key_code_special::KEYC_IC.0 as key_code | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KIC6,
        key: key_code_special::KEYC_IC.0 as key_code | KEYC_SHIFT | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KIC7,
        key: key_code_special::KEYC_IC.0 as key_code | KEYC_META | KEYC_IMPLIED_META | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KLFT2,
        key: key_code_special::KEYC_LEFT.0 as key_code | KEYC_SHIFT,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KLFT3,
        key: key_code_special::KEYC_LEFT.0 as key_code | KEYC_META | KEYC_IMPLIED_META,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KLFT4,
        key: key_code_special::KEYC_LEFT.0 as key_code | KEYC_SHIFT | KEYC_META | KEYC_IMPLIED_META,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KLFT5,
        key: key_code_special::KEYC_LEFT.0 as key_code | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KLFT6,
        key: key_code_special::KEYC_LEFT.0 as key_code | KEYC_SHIFT | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KLFT7,
        key: key_code_special::KEYC_LEFT.0 as key_code | KEYC_META | KEYC_IMPLIED_META | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KNXT2,
        key: key_code_special::KEYC_NPAGE.0 as key_code | KEYC_SHIFT,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KNXT3,
        key: key_code_special::KEYC_NPAGE.0 as key_code | KEYC_META | KEYC_IMPLIED_META,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KNXT4,
        key: key_code_special::KEYC_NPAGE.0 as key_code
            | KEYC_SHIFT
            | KEYC_META
            | KEYC_IMPLIED_META,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KNXT5,
        key: key_code_special::KEYC_NPAGE.0 as key_code | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KNXT6,
        key: key_code_special::KEYC_NPAGE.0 as key_code | KEYC_SHIFT | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KNXT7,
        key: key_code_special::KEYC_NPAGE.0 as key_code | KEYC_META | KEYC_IMPLIED_META | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KPRV2,
        key: key_code_special::KEYC_PPAGE.0 as key_code | KEYC_SHIFT,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KPRV3,
        key: key_code_special::KEYC_PPAGE.0 as key_code | KEYC_META | KEYC_IMPLIED_META,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KPRV4,
        key: key_code_special::KEYC_PPAGE.0 as key_code
            | KEYC_SHIFT
            | KEYC_META
            | KEYC_IMPLIED_META,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KPRV5,
        key: key_code_special::KEYC_PPAGE.0 as key_code | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KPRV6,
        key: key_code_special::KEYC_PPAGE.0 as key_code | KEYC_SHIFT | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KPRV7,
        key: key_code_special::KEYC_PPAGE.0 as key_code | KEYC_META | KEYC_IMPLIED_META | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KRIT2,
        key: key_code_special::KEYC_RIGHT.0 as key_code | KEYC_SHIFT,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KRIT3,
        key: key_code_special::KEYC_RIGHT.0 as key_code | KEYC_META | KEYC_IMPLIED_META,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KRIT4,
        key: key_code_special::KEYC_RIGHT.0 as key_code
            | KEYC_SHIFT
            | KEYC_META
            | KEYC_IMPLIED_META,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KRIT5,
        key: key_code_special::KEYC_RIGHT.0 as key_code | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KRIT6,
        key: key_code_special::KEYC_RIGHT.0 as key_code | KEYC_SHIFT | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KRIT7,
        key: key_code_special::KEYC_RIGHT.0 as key_code | KEYC_META | KEYC_IMPLIED_META | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KRI,
        key: key_code_special::KEYC_UP.0 as key_code | KEYC_SHIFT,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KUP2,
        key: key_code_special::KEYC_UP.0 as key_code | KEYC_SHIFT,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KUP3,
        key: key_code_special::KEYC_UP.0 as key_code | KEYC_META | KEYC_IMPLIED_META,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KUP4,
        key: key_code_special::KEYC_UP.0 as key_code | KEYC_SHIFT | KEYC_META | KEYC_IMPLIED_META,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KUP5,
        key: key_code_special::KEYC_UP.0 as key_code | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KUP6,
        key: key_code_special::KEYC_UP.0 as key_code | KEYC_SHIFT | KEYC_CTRL,
    },
    tty_default_key_code {
        code: tty_code_code::TTYC_KUP7,
        key: key_code_special::KEYC_UP.0 as key_code | KEYC_META | KEYC_IMPLIED_META | KEYC_CTRL,
    },
];
unsafe extern "C" fn tty_keys_add(
    mut tty: *mut tty,
    mut s: *const ::core::ffi::c_char,
    mut key: key_code,
) {
    let mut tk: *mut tty_key = ::core::ptr::null_mut::<tty_key>();
    let mut size: size_t = 0;
    let mut keystr: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    keystr = key_string_lookup_key(key, 1 as ::core::ffi::c_int);
    tk = tty_keys_find(tty, s, strlen(s), &raw mut size) as *mut tty_key;
    if tk.is_null() {
        log_debug(
            b"new key %s: 0x%llx (%s)\0".as_ptr() as *const ::core::ffi::c_char,
            s,
            key,
            keystr,
        );
        tty_keys_add1(&raw mut (*tty).key_tree, s, key);
    } else {
        log_debug(
            b"replacing key %s: 0x%llx (%s)\0".as_ptr() as *const ::core::ffi::c_char,
            s,
            key,
            keystr,
        );
        (*tk).key = key;
    };
}
unsafe extern "C" fn tty_keys_add1(
    mut tkp: *mut *mut tty_key,
    mut s: *const ::core::ffi::c_char,
    mut key: key_code,
) {
    let mut tk: *mut tty_key = ::core::ptr::null_mut::<tty_key>();
    tk = *tkp;
    if tk.is_null() {
        *tkp = xcalloc(1 as size_t, ::core::mem::size_of::<tty_key>()) as *mut tty_key;
        tk = *tkp;
        (*tk).ch = *s;
        (*tk).key = key_code_special::KEYC_UNKNOWN.0 as key_code;
    }
    if *s as ::core::ffi::c_int == (*tk).ch as ::core::ffi::c_int {
        s = s.offset(1);
        if *s as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
            (*tk).key = key;
            return;
        }
        tkp = &raw mut (*tk).next;
    } else if (*s as ::core::ffi::c_int) < (*tk).ch as ::core::ffi::c_int {
        tkp = &raw mut (*tk).left;
    } else if *s as ::core::ffi::c_int > (*tk).ch as ::core::ffi::c_int {
        tkp = &raw mut (*tk).right;
    }
    tty_keys_add1(tkp, s, key);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_keys_build(mut tty: *mut tty) {
    let mut tdkr: *const tty_default_key_raw = ::core::ptr::null::<tty_default_key_raw>();
    let mut tdkx: *const tty_default_key_xterm = ::core::ptr::null::<tty_default_key_xterm>();
    let mut tdkc: *const tty_default_key_code = ::core::ptr::null::<tty_default_key_code>();
    let mut i: u_int = 0;
    let mut j: u_int = 0;
    let mut s: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    let mut ov: *mut options_value = ::core::ptr::null_mut::<options_value>();
    let mut copy: [::core::ffi::c_char; 16] = [0; 16];
    let mut key: key_code = 0;
    if !(*tty).key_tree.is_null() {
        tty_keys_free(tty);
    }
    (*tty).key_tree = ::core::ptr::null_mut::<tty_key>();
    i = 0 as u_int;
    while (i as usize)
        < ::core::mem::size_of::<[tty_default_key_xterm; 30]>()
            .wrapping_div(::core::mem::size_of::<tty_default_key_xterm>())
    {
        tdkx =
            (&raw const tty_default_xterm_keys as *const tty_default_key_xterm).offset(i as isize);
        j = 2 as u_int;
        while (j as usize)
            < ::core::mem::size_of::<[key_code; 10]>()
                .wrapping_div(::core::mem::size_of::<key_code>())
        {
            strlcpy(
                &raw mut copy as *mut ::core::ffi::c_char,
                (*tdkx).template,
                ::core::mem::size_of::<[::core::ffi::c_char; 16]>(),
            );
            copy[strcspn(
                &raw mut copy as *mut ::core::ffi::c_char,
                b"_\0".as_ptr() as *const ::core::ffi::c_char,
            )] = ('0' as u_int).wrapping_add(j) as ::core::ffi::c_char;
            key = (*tdkx).key | tty_default_xterm_modifiers[j as usize];
            tty_keys_add(tty, &raw mut copy as *mut ::core::ffi::c_char, key);
            j = j.wrapping_add(1);
        }
        i = i.wrapping_add(1);
    }
    i = 0 as u_int;
    while (i as usize)
        < ::core::mem::size_of::<[tty_default_key_raw; 102]>()
            .wrapping_div(::core::mem::size_of::<tty_default_key_raw>())
    {
        tdkr = (&raw const tty_default_raw_keys as *const tty_default_key_raw).offset(i as isize);
        s = (*tdkr).string;
        if *s as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
            tty_keys_add(tty, s, (*tdkr).key);
        }
        i = i.wrapping_add(1);
    }
    i = 0 as u_int;
    while (i as usize)
        < ::core::mem::size_of::<[tty_default_key_code; 136]>()
            .wrapping_div(::core::mem::size_of::<tty_default_key_code>())
    {
        tdkc = (&raw const tty_default_code_keys as *const tty_default_key_code).offset(i as isize);
        s = tty_term_string((*tty).term, (*tdkc).code);
        if *s as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
            tty_keys_add(tty, s, (*tdkc).key);
        }
        i = i.wrapping_add(1);
    }
    o = options_get(
        global_options,
        b"user-keys\0".as_ptr() as *const ::core::ffi::c_char,
    );
    if !o.is_null() {
        i = 0 as u_int;
        while i <= KEYC_NUSER as u_int {
            ov = options_array_get_index(o, i);
            if !ov.is_null() {
                tty_keys_add(
                    tty,
                    (*ov).string,
                    key_code_special::KEYC_USER
                        .0
                        .wrapping_add(i as ::core::ffi::c_ulong) as key_code,
                );
            }
            i = i.wrapping_add(1);
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_keys_free(mut tty: *mut tty) {
    tty_keys_free1((*tty).key_tree);
}
unsafe extern "C" fn tty_keys_free1(mut tk: *mut tty_key) {
    if !(*tk).next.is_null() {
        tty_keys_free1((*tk).next);
    }
    if !(*tk).left.is_null() {
        tty_keys_free1((*tk).left);
    }
    if !(*tk).right.is_null() {
        tty_keys_free1((*tk).right);
    }
    free(tk as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn tty_keys_find(
    mut tty: *mut tty,
    mut buf: *const ::core::ffi::c_char,
    mut len: size_t,
    mut size: *mut size_t,
) -> *mut tty_key {
    *size = 0 as size_t;
    return tty_keys_find1((*tty).key_tree, buf, len, size);
}
unsafe extern "C" fn tty_keys_find1(
    mut tk: *mut tty_key,
    mut buf: *const ::core::ffi::c_char,
    mut len: size_t,
    mut size: *mut size_t,
) -> *mut tty_key {
    if len == 0 as size_t {
        return ::core::ptr::null_mut::<tty_key>();
    }
    if tk.is_null() {
        return ::core::ptr::null_mut::<tty_key>();
    }
    if (*tk).ch as ::core::ffi::c_int == *buf as ::core::ffi::c_int {
        buf = buf.offset(1);
        len = len.wrapping_sub(1);
        *size = (*size).wrapping_add(1);
        if len == 0 as size_t
            || (*tk).next.is_null() && (*tk).key != key_code_special::KEYC_UNKNOWN.0 as key_code
        {
            return tk;
        }
        tk = (*tk).next;
    } else if (*buf as ::core::ffi::c_int) < (*tk).ch as ::core::ffi::c_int {
        tk = (*tk).left;
    } else if *buf as ::core::ffi::c_int > (*tk).ch as ::core::ffi::c_int {
        tk = (*tk).right;
    }
    return tty_keys_find1(tk, buf, len, size);
}
unsafe extern "C" fn tty_keys_partial_paste_end(
    mut buf: *const ::core::ffi::c_char,
    mut len: size_t,
) -> ::core::ffi::c_int {
    static mut paste_end: [::core::ffi::c_char; 7] =
        unsafe { ::core::mem::transmute::<[u8; 7], [::core::ffi::c_char; 7]>(*b"\x1B[201~\0") };
    let mut paste_end_len: size_t =
        ::core::mem::size_of::<[::core::ffi::c_char; 7]>().wrapping_sub(1 as size_t);
    if len == 0 as size_t || len >= paste_end_len {
        return 0 as ::core::ffi::c_int;
    }
    return (memcmp(
        buf as *const ::core::ffi::c_void,
        &raw const paste_end as *const ::core::ffi::c_char as *const ::core::ffi::c_void,
        len,
    ) == 0 as ::core::ffi::c_int) as ::core::ffi::c_int;
}
unsafe extern "C" fn tty_keys_next1(
    mut tty: *mut tty,
    mut buf: *const ::core::ffi::c_char,
    mut len: size_t,
    mut key: *mut key_code,
    mut size: *mut size_t,
    mut expired: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut c: *mut client = (*tty).client;
    let mut tk: *mut tty_key = ::core::ptr::null_mut::<tty_key>();
    let mut tk1: *mut tty_key = ::core::ptr::null_mut::<tty_key>();
    let mut ud: utf8_data = utf8_data {
        data: [0; 32],
        have: 0,
        size: 0,
        width: 0,
    };
    let mut more: utf8_state = utf8_state::UTF8_MORE;
    let mut uc: utf8_char = 0;
    let mut i: u_int = 0;
    log_debug(
        b"%s: next key is %zu (%.*s) (expired=%d)\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        len,
        len as ::core::ffi::c_int,
        buf,
        expired,
    );
    tk = tty_keys_find(tty, buf, len, size) as *mut tty_key;
    if !tk.is_null() && (*tk).key != key_code_special::KEYC_UNKNOWN.0 as key_code {
        tk1 = tk;
        loop {
            log_debug(
                b"%s: keys in list: %#llx\0".as_ptr() as *const ::core::ffi::c_char,
                (*c).name,
                (*tk1).key,
            );
            tk1 = (*tk1).next;
            if tk1.is_null() {
                break;
            }
        }
        if !(*tk).next.is_null() && expired == 0 {
            return 1 as ::core::ffi::c_int;
        }
        *key = (*tk).key;
        if *key & KEYC_MASK_KEY == key_code_special::KEYC_PASTE_START.0 as ::core::ffi::c_ulonglong
        {
            (*tty).flags |= TTY_BRACKETPASTE;
        } else if *key & KEYC_MASK_KEY
            == key_code_special::KEYC_PASTE_END.0 as ::core::ffi::c_ulonglong
        {
            (*tty).flags &= !TTY_BRACKETPASTE;
        }
        return 0 as ::core::ffi::c_int;
    }
    more = utf8_open(&raw mut ud, *buf as u_char);
    if more.0 == utf8_state::UTF8_MORE.0 {
        *size = ud.size as size_t;
        if len < ud.size as size_t {
            if expired == 0 {
                return 1 as ::core::ffi::c_int;
            }
            return -1 as ::core::ffi::c_int;
        }
        i = 1 as u_int;
        while i < ud.size as u_int {
            more = utf8_append(&raw mut ud, *buf.offset(i as isize) as u_char);
            i = i.wrapping_add(1);
        }
        if more.0 != utf8_state::UTF8_DONE.0 {
            return -1 as ::core::ffi::c_int;
        }
        if utf8_from_data(&raw mut ud, &raw mut uc).0 != utf8_state::UTF8_DONE.0 {
            return -1 as ::core::ffi::c_int;
        }
        *key = uc as key_code;
        log_debug(
            b"%s: UTF-8 key %.*s %#llx\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).name,
            ud.size as ::core::ffi::c_int,
            &raw mut ud.data as *mut u_char,
            *key,
        );
        return 0 as ::core::ffi::c_int;
    }
    return -1 as ::core::ffi::c_int;
}
unsafe extern "C" fn tty_keys_winsz(
    mut tty: *mut tty,
    mut buf: *const ::core::ffi::c_char,
    mut len: size_t,
    mut size: *mut size_t,
) -> ::core::ffi::c_int {
    let mut c: *mut client = (*tty).client;
    let mut end: size_t = 0;
    let mut tmp: [::core::ffi::c_char; 64] = [0; 64];
    let mut sx: u_int = 0;
    let mut sy: u_int = 0;
    let mut xpixel: u_int = 0;
    let mut ypixel: u_int = 0;
    let mut char_x: u_int = 0;
    let mut char_y: u_int = 0;
    *size = 0 as size_t;
    if (*tty).flags & TTY_WINSIZEQUERY == 0 {
        return -1 as ::core::ffi::c_int;
    }
    if *buf.offset(0isize) as ::core::ffi::c_int != '\u{1b}' as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    if len == 1 as size_t {
        return 1 as ::core::ffi::c_int;
    }
    if *buf.offset(1isize) as ::core::ffi::c_int != '[' as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    if len == 2 as size_t {
        return 1 as ::core::ffi::c_int;
    }
    end = 2 as size_t;
    while end < len && end != ::core::mem::size_of::<[::core::ffi::c_char; 64]>() {
        if *buf.offset(end as isize) as ::core::ffi::c_int == 't' as ::core::ffi::c_int {
            break;
        }
        if *(*__ctype_b_loc())
            .offset(*buf.offset(end as isize) as u_char as ::core::ffi::c_int as isize)
            as ::core::ffi::c_int
            & C2Rust_Unnamed::_ISdigit.0 as ::core::ffi::c_int as ::core::ffi::c_ushort
                as ::core::ffi::c_int
            == 0
            && *buf.offset(end as isize) as ::core::ffi::c_int != ';' as ::core::ffi::c_int
        {
            break;
        }
        end = end.wrapping_add(1);
    }
    if end == len {
        return 1 as ::core::ffi::c_int;
    }
    if end == ::core::mem::size_of::<[::core::ffi::c_char; 64]>()
        || *buf.offset(end as isize) as ::core::ffi::c_int != 't' as ::core::ffi::c_int
    {
        return -1 as ::core::ffi::c_int;
    }
    memcpy(
        &raw mut tmp as *mut ::core::ffi::c_char as *mut ::core::ffi::c_void,
        buf.offset(2 as ::core::ffi::c_int as isize) as *const ::core::ffi::c_void,
        end.wrapping_sub(2 as size_t),
    );
    tmp[end.wrapping_sub(2 as size_t)] = '\0' as ::core::ffi::c_char;
    if sscanf(
        &raw mut tmp as *mut ::core::ffi::c_char,
        b"8;%u;%u\0".as_ptr() as *const ::core::ffi::c_char,
        &raw mut sy,
        &raw mut sx,
    ) == 2 as ::core::ffi::c_int
    {
        tty_set_size(tty, sx, sy, (*tty).xpixel, (*tty).ypixel);
        *size = end.wrapping_add(1 as size_t);
        return 0 as ::core::ffi::c_int;
    } else if sscanf(
        &raw mut tmp as *mut ::core::ffi::c_char,
        b"4;%u;%u\0".as_ptr() as *const ::core::ffi::c_char,
        &raw mut ypixel,
        &raw mut xpixel,
    ) == 2 as ::core::ffi::c_int
    {
        char_x = if xpixel != 0 && (*tty).sx != 0 {
            xpixel.wrapping_div((*tty).sx)
        } else {
            0 as u_int
        };
        char_y = if ypixel != 0 && (*tty).sy != 0 {
            ypixel.wrapping_div((*tty).sy)
        } else {
            0 as u_int
        };
        tty_set_size(tty, (*tty).sx, (*tty).sy, char_x, char_y);
        tty_invalidate(tty);
        (*tty).flags &= !TTY_WINSIZEQUERY;
        *size = end.wrapping_add(1 as size_t);
        return 0 as ::core::ffi::c_int;
    }
    log_debug(
        b"%s: unrecognized window size sequence: %s\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        &raw mut tmp as *mut ::core::ffi::c_char,
    );
    return -1 as ::core::ffi::c_int;
}

pub(crate) unsafe fn tty_keys_feed(
    tty: *mut tty,
    bytes: &[u8],
) -> Result<(), std::collections::TryReserveError> {
    (*(*tty).input).try_reserve(bytes.len())?;
    (*(*tty).input).extend_from_slice(bytes);
    while tty_keys_next(tty) != 0 {}
    Ok(())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_keys_next(mut tty: *mut tty) -> ::core::ffi::c_int {
    enum C2Rust_Block {
        complete_key,
        partial_key,
        first_key,
    }
    let mut c2rust_current_block: C2Rust_Block;
    let mut c: *mut client = (*tty).client;
    let mut buf: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut len: size_t = 0;
    let mut size: size_t = 0;
    let mut bspace: cc_t = 0;
    let mut delay: ::core::ffi::c_int = 0;
    let mut expired: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut n: ::core::ffi::c_int = 0;
    let mut bg: ::core::ffi::c_int = (*tty).bg;
    let mut key: key_code = 0;
    let mut onlykey: key_code = 0;
    let mut m: mouse_event = mouse_event {
        valid: 0 as ::core::ffi::c_int,
        ignore: 0,
        key: 0,
        statusat: 0,
        statuslines: 0,
        x: 0,
        y: 0,
        b: 0,
        lx: 0,
        ly: 0,
        lb: 0,
        ox: 0,
        oy: 0,
        s: 0,
        w: 0,
        wp: 0,
        sgr_type: 0,
        sgr_b: 0,
    };
    let mut event: *mut key_event = ::core::ptr::null_mut::<key_event>();
    buf = (*(*tty).input).as_ptr().cast();
    len = (*(*tty).input).len();
    if len == 0 as size_t {
        return 0 as ::core::ffi::c_int;
    }
    log_debug(
        b"%s: keys are %zu (%.*s)\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        len,
        len as ::core::ffi::c_int,
        buf,
    );
    '_partial_key: {
        match tty_keys_clipboard(tty, buf, len, &raw mut size) {
            0 => {
                key = key_code_special::KEYC_UNKNOWN.0 as key_code;
                c2rust_current_block = C2Rust_Block::complete_key;
                break '_partial_key;
            }
            -1 => {}
            1 => {
                c2rust_current_block = C2Rust_Block::partial_key;
                break '_partial_key;
            }
            _ => {}
        }
        match tty_keys_sync(tty, buf, len, &raw mut size) {
            0 => {
                key = key_code_special::KEYC_UNKNOWN.0 as key_code;
                c2rust_current_block = C2Rust_Block::complete_key;
                break '_partial_key;
            }
            -1 => {}
            1 => {
                c2rust_current_block = C2Rust_Block::partial_key;
                break '_partial_key;
            }
            _ => {}
        }
        match tty_keys_device_attributes(tty, buf, len, &raw mut size) {
            0 => {
                key = key_code_special::KEYC_UNKNOWN.0 as key_code;
                c2rust_current_block = C2Rust_Block::complete_key;
                break '_partial_key;
            }
            -1 => {}
            1 => {
                c2rust_current_block = C2Rust_Block::partial_key;
                break '_partial_key;
            }
            _ => {}
        }
        match tty_keys_device_attributes2(tty, buf, len, &raw mut size) {
            0 => {
                key = key_code_special::KEYC_UNKNOWN.0 as key_code;
                c2rust_current_block = C2Rust_Block::complete_key;
                break '_partial_key;
            }
            -1 => {}
            1 => {
                c2rust_current_block = C2Rust_Block::partial_key;
                break '_partial_key;
            }
            _ => {}
        }
        match tty_keys_extended_device_attributes(tty, buf, len, &raw mut size) {
            0 => {
                key = key_code_special::KEYC_UNKNOWN.0 as key_code;
                c2rust_current_block = C2Rust_Block::complete_key;
                break '_partial_key;
            }
            -1 => {}
            1 => {
                c2rust_current_block = C2Rust_Block::partial_key;
                break '_partial_key;
            }
            _ => {}
        }
        match tty_keys_colours(
            tty,
            buf,
            len,
            &raw mut size,
            &raw mut (*tty).fg,
            &raw mut (*tty).bg,
        ) {
            0 => {
                key = key_code_special::KEYC_UNKNOWN.0 as key_code;
                if (*tty).bg != bg {
                    server_client_update_theme_colours(c);
                }
                session_theme_changed((*c).session);
                c2rust_current_block = C2Rust_Block::complete_key;
                break '_partial_key;
            }
            -1 => {}
            1 => {
                if (*tty).bg != bg {
                    server_client_update_theme_colours(c);
                }
                session_theme_changed((*c).session);
                c2rust_current_block = C2Rust_Block::partial_key;
                break '_partial_key;
            }
            _ => {}
        }
        match tty_keys_palette(tty, buf, len, &raw mut size) {
            0 => {
                key = key_code_special::KEYC_UNKNOWN.0 as key_code;
                c2rust_current_block = C2Rust_Block::complete_key;
                break '_partial_key;
            }
            -1 => {}
            1 => {
                c2rust_current_block = C2Rust_Block::partial_key;
                break '_partial_key;
            }
            _ => {}
        }
        match tty_keys_mouse(tty, buf, len, &raw mut size, &raw mut m) {
            0 => {
                key = key_code_special::KEYC_MOUSE.0 as key_code;
                c2rust_current_block = C2Rust_Block::complete_key;
                break '_partial_key;
            }
            -1 => {}
            -2 => {
                key = key_code_special::KEYC_MOUSE.0 as key_code;
                log_debug(
                    b"%s: discard key %.*s %#llx\0".as_ptr() as *const ::core::ffi::c_char,
                    (*c).name,
                    size as ::core::ffi::c_int,
                    buf,
                    key,
                );
                (*(*tty).input).drain(..size);
                return 1 as ::core::ffi::c_int;
            }
            1 => {
                c2rust_current_block = C2Rust_Block::partial_key;
                break '_partial_key;
            }
            _ => {}
        }
        match tty_keys_extended_key(tty, buf, len, &raw mut size, &raw mut key) {
            0 => {
                c2rust_current_block = C2Rust_Block::complete_key;
                break '_partial_key;
            }
            -1 => {}
            1 => {
                c2rust_current_block = C2Rust_Block::partial_key;
                break '_partial_key;
            }
            _ => {}
        }
        match tty_keys_winsz(tty, buf, len, &raw mut size) {
            0 => {
                key = key_code_special::KEYC_UNKNOWN.0 as key_code;
                c2rust_current_block = C2Rust_Block::complete_key;
            }
            1 => {
                c2rust_current_block = C2Rust_Block::partial_key;
            }
            -1 | _ => {
                c2rust_current_block = C2Rust_Block::first_key;
            }
        }
    }
    loop {
        match c2rust_current_block {
            C2Rust_Block::partial_key => {
                log_debug(
                    b"%s: partial key %.*s\0".as_ptr() as *const ::core::ffi::c_char,
                    (*c).name,
                    len as ::core::ffi::c_int,
                    buf,
                );
                if (*tty).flags & TTY_TIMER != 0 {
                    if (*(*tty).native).key_expired {
                        expired = 1 as ::core::ffi::c_int;
                        c2rust_current_block = C2Rust_Block::first_key;
                    } else {
                        return 0 as ::core::ffi::c_int;
                    }
                } else {
                    delay = options_get_number(
                        global_options,
                        b"escape-time\0".as_ptr() as *const ::core::ffi::c_char,
                    ) as ::core::ffi::c_int;
                    if delay == 0 as ::core::ffi::c_int {
                        delay = 1 as ::core::ffi::c_int;
                    }
                    if (*tty).flags & TTY_BRACKETPASTE != 0
                        && tty_keys_partial_paste_end(buf, len) != 0
                    {
                        log_debug(
                            b"%s: increasing delay (partial paste end)\0".as_ptr()
                                as *const ::core::ffi::c_char,
                            (*c).name,
                        );
                        if delay < 500 as ::core::ffi::c_int {
                            delay = 500 as ::core::ffi::c_int;
                        }
                    }
                    if (*tty).flags & (TTY_WAITFG | TTY_WAITBG) != 0
                        || (*tty).flags & (TTY_OSC52QUERY | TTY_WINSIZEQUERY) != 0
                        || (*tty).flags & TTY_ALL_REQUEST_FLAGS != TTY_ALL_REQUEST_FLAGS
                        || !(*c).input_requests.tqh_first.is_null()
                    {
                        log_debug(
                            b"%s: increasing delay (active query)\0".as_ptr()
                                as *const ::core::ffi::c_char,
                            (*c).name,
                        );
                        if delay < 500 as ::core::ffi::c_int {
                            delay = 500 as ::core::ffi::c_int;
                        }
                    }
                    tty_arm_deadline(
                        tty,
                        DeadlineKind::TtyKey,
                        std::time::Duration::from_millis(delay as u64),
                    );
                    (*tty).flags |= TTY_TIMER;
                    return 0 as ::core::ffi::c_int;
                }
            }
            C2Rust_Block::complete_key => {
                log_debug(
                    b"%s: complete key %.*s %#llx\0".as_ptr() as *const ::core::ffi::c_char,
                    (*c).name,
                    size as ::core::ffi::c_int,
                    buf,
                    key,
                );
                tty_cancel_deadline(tty, DeadlineKind::TtyKey);
                (*tty).flags &= !TTY_TIMER;
                if key == key_code_special::KEYC_FOCUS_OUT.0 as key_code {
                    (*c).flags &= !CLIENT_FOCUSED as uint64_t;
                    window_update_focus((*(*(*c).session).curw).window);
                    events_fire_client(
                        b"client-focus-out\0".as_ptr() as *const ::core::ffi::c_char,
                        c,
                    );
                } else if key == key_code_special::KEYC_FOCUS_IN.0 as key_code {
                    (*c).flags |= CLIENT_FOCUSED as uint64_t;
                    events_fire_client(
                        b"client-focus-in\0".as_ptr() as *const ::core::ffi::c_char,
                        c,
                    );
                    window_update_focus((*(*(*c).session).curw).window);
                }
                if key != key_code_special::KEYC_UNKNOWN.0 as key_code {
                    event =
                        xcalloc(1 as size_t, ::core::mem::size_of::<key_event>()) as *mut key_event;
                    (*event).key = key;
                    memcpy(
                        &raw mut (*event).m as *mut ::core::ffi::c_void,
                        &raw mut m as *const ::core::ffi::c_void,
                        ::core::mem::size_of::<mouse_event>(),
                    );
                    (*event).buf = xmalloc(size) as *mut ::core::ffi::c_char;
                    (*event).len = size;
                    memcpy(
                        (*event).buf as *mut ::core::ffi::c_void,
                        buf as *const ::core::ffi::c_void,
                        (*event).len,
                    );
                    if server_client_handle_key(c, event) == 0 {
                        free((*event).buf as *mut ::core::ffi::c_void);
                        free(event as *mut ::core::ffi::c_void);
                    }
                }
                (*(*tty).input).drain(..size);
                return 1 as ::core::ffi::c_int;
            }
            C2Rust_Block::first_key => {
                n = tty_keys_next1(tty, buf, len, &raw mut key, &raw mut size, expired);
                if n == 0 as ::core::ffi::c_int {
                    c2rust_current_block = C2Rust_Block::complete_key;
                    continue;
                }
                if n == 1 as ::core::ffi::c_int {
                    c2rust_current_block = C2Rust_Block::partial_key;
                    continue;
                }
                if *buf as ::core::ffi::c_int == '\u{1b}' as ::core::ffi::c_int && len > 1 as size_t
                {
                    n = tty_keys_next1(
                        tty,
                        buf.offset(1 as ::core::ffi::c_int as isize),
                        len.wrapping_sub(1 as size_t),
                        &raw mut key,
                        &raw mut size,
                        expired,
                    );
                    if n == 0 as ::core::ffi::c_int {
                        if key & KEYC_IMPLIED_META != 0 {
                            key = '\u{1b}' as key_code;
                            size = 1 as size_t;
                            c2rust_current_block = C2Rust_Block::complete_key;
                            continue;
                        } else {
                            key |= KEYC_META;
                            size = size.wrapping_add(1);
                            c2rust_current_block = C2Rust_Block::complete_key;
                            continue;
                        }
                    } else if n == 1 as ::core::ffi::c_int {
                        c2rust_current_block = C2Rust_Block::partial_key;
                        continue;
                    }
                }
                if *buf as ::core::ffi::c_int == '\u{1b}' as ::core::ffi::c_int
                    && len >= 2 as size_t
                {
                    key = (*buf.offset(1isize) as u_char as ::core::ffi::c_ulonglong | KEYC_META)
                        as key_code;
                    size = 2 as size_t;
                } else {
                    key = *buf.offset(0isize) as u_char as key_code;
                    size = 1 as size_t;
                }
                if key & KEYC_MASK_KEY
                    == c0_control::C0_NUL.0 as ::core::ffi::c_int as ::core::ffi::c_ulonglong
                {
                    key =
                        (' ' as ::core::ffi::c_ulonglong | KEYC_CTRL | key & KEYC_META) as key_code;
                }
                bspace = (*tty)
                    .tio
                    .as_ref()
                    .map(|termios| termios.control_chars[VERASE as usize])
                    .unwrap_or(_POSIX_VDISABLE as cc_t);
                if bspace as ::core::ffi::c_int != _POSIX_VDISABLE {
                    if key == bspace as key_code {
                        log_debug(
                            b"%s: key %#llx is BSpace\0".as_ptr() as *const ::core::ffi::c_char,
                            (*c).name,
                            key,
                        );
                        key = key_code_special::KEYC_BSPACE.0 as key_code;
                    }
                    if key == bspace as ::core::ffi::c_ulonglong | KEYC_META {
                        log_debug(
                            b"%s: key %#llx is M-BSpace\0".as_ptr() as *const ::core::ffi::c_char,
                            (*c).name,
                            key,
                        );
                        key = (key_code_special::KEYC_BSPACE.0 as ::core::ffi::c_ulonglong
                            | KEYC_META) as key_code;
                    }
                }
                onlykey = (key & KEYC_MASK_KEY) as key_code;
                if onlykey < 0x20 as key_code
                    && onlykey != c0_control::C0_HT.0 as ::core::ffi::c_int as key_code
                    && onlykey != c0_control::C0_CR.0 as ::core::ffi::c_int as key_code
                    && onlykey != c0_control::C0_ESC.0 as ::core::ffi::c_int as key_code
                {
                    onlykey |= 0x40 as key_code;
                    if onlykey >= 'A' as key_code && onlykey <= 'Z' as key_code {
                        onlykey |= 0x20 as key_code;
                    }
                    key = (onlykey | KEYC_CTRL | key & KEYC_META) as key_code;
                }
                c2rust_current_block = C2Rust_Block::complete_key;
            }
        }
    }
}
unsafe extern "C" fn tty_keys_extended_key(
    mut tty: *mut tty,
    mut buf: *const ::core::ffi::c_char,
    mut len: size_t,
    mut size: *mut size_t,
    mut key: *mut key_code,
) -> ::core::ffi::c_int {
    let mut c: *mut client = (*tty).client;
    let mut end: size_t = 0;
    let mut number: u_int = 0;
    let mut modifiers: u_int = 0;
    let mut tmp: [::core::ffi::c_char; 64] = [0; 64];
    let mut bspace: cc_t = 0;
    let mut nkey: key_code = 0;
    let mut onlykey: key_code = 0;
    let mut ud: utf8_data = utf8_data {
        data: [0; 32],
        have: 0,
        size: 0,
        width: 0,
    };
    let mut uc: utf8_char = 0;
    *size = 0 as size_t;
    if *buf.offset(0isize) as ::core::ffi::c_int != '\u{1b}' as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    if len == 1 as size_t {
        return 1 as ::core::ffi::c_int;
    }
    if *buf.offset(1isize) as ::core::ffi::c_int != '[' as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    if len == 2 as size_t {
        return 1 as ::core::ffi::c_int;
    }
    end = 2 as size_t;
    while end < len && end != ::core::mem::size_of::<[::core::ffi::c_char; 64]>() {
        if *buf.offset(end as isize) as ::core::ffi::c_int == '~' as ::core::ffi::c_int {
            break;
        }
        if *(*__ctype_b_loc())
            .offset(*buf.offset(end as isize) as u_char as ::core::ffi::c_int as isize)
            as ::core::ffi::c_int
            & C2Rust_Unnamed::_ISdigit.0 as ::core::ffi::c_int as ::core::ffi::c_ushort
                as ::core::ffi::c_int
            == 0
            && *buf.offset(end as isize) as ::core::ffi::c_int != ';' as ::core::ffi::c_int
        {
            break;
        }
        end = end.wrapping_add(1);
    }
    if end == len {
        return 1 as ::core::ffi::c_int;
    }
    if end == ::core::mem::size_of::<[::core::ffi::c_char; 64]>()
        || *buf.offset(end as isize) as ::core::ffi::c_int != '~' as ::core::ffi::c_int
            && *buf.offset(end as isize) as ::core::ffi::c_int != 'u' as ::core::ffi::c_int
    {
        return -1 as ::core::ffi::c_int;
    }
    memcpy(
        &raw mut tmp as *mut ::core::ffi::c_char as *mut ::core::ffi::c_void,
        buf.offset(2 as ::core::ffi::c_int as isize) as *const ::core::ffi::c_void,
        end.wrapping_sub(2 as size_t),
    );
    tmp[end.wrapping_sub(2 as size_t)] = '\0' as ::core::ffi::c_char;
    if *buf.offset(end as isize) as ::core::ffi::c_int == '~' as ::core::ffi::c_int {
        if sscanf(
            &raw mut tmp as *mut ::core::ffi::c_char,
            b"27;%u;%u\0".as_ptr() as *const ::core::ffi::c_char,
            &raw mut modifiers,
            &raw mut number,
        ) != 2 as ::core::ffi::c_int
        {
            return -1 as ::core::ffi::c_int;
        }
    } else if sscanf(
        &raw mut tmp as *mut ::core::ffi::c_char,
        b"%u;%u\0".as_ptr() as *const ::core::ffi::c_char,
        &raw mut number,
        &raw mut modifiers,
    ) != 2 as ::core::ffi::c_int
    {
        return -1 as ::core::ffi::c_int;
    }
    *size = end.wrapping_add(1 as size_t);
    bspace = (*tty)
        .tio
        .as_ref()
        .map(|termios| termios.control_chars[VERASE as usize])
        .unwrap_or(_POSIX_VDISABLE as cc_t);
    if bspace as ::core::ffi::c_int != _POSIX_VDISABLE && number == bspace as u_int {
        nkey = key_code_special::KEYC_BSPACE.0 as key_code;
    } else {
        nkey = number as key_code;
    }
    if nkey != key_code_special::KEYC_BSPACE.0 as key_code
        && nkey & !(0x7f as ::core::ffi::c_int) as key_code != 0
    {
        if utf8_fromwc(nkey as wchar_t, &raw mut ud).0 == utf8_state::UTF8_DONE.0
            && utf8_from_data(&raw mut ud, &raw mut uc).0 == utf8_state::UTF8_DONE.0
        {
            nkey = uc as key_code;
        } else {
            return -1 as ::core::ffi::c_int;
        }
    }
    if modifiers > 0 as u_int {
        modifiers = modifiers.wrapping_sub(1);
        if modifiers & 1 as u_int != 0 {
            nkey |= KEYC_SHIFT;
        }
        if modifiers & 2 as u_int != 0 {
            nkey |= KEYC_META | KEYC_IMPLIED_META;
        }
        if modifiers & 4 as u_int != 0 {
            nkey |= KEYC_CTRL;
        }
        if modifiers & 8 as u_int != 0 {
            nkey |= KEYC_META | KEYC_IMPLIED_META;
        }
    }
    if nkey & KEYC_MASK_KEY == '\t' as ::core::ffi::c_ulonglong && nkey & KEYC_SHIFT != 0 {
        nkey = (key_code_special::KEYC_BTAB.0 as ::core::ffi::c_ulonglong
            | nkey & !KEYC_MASK_KEY & !KEYC_SHIFT) as key_code;
    }
    onlykey = (nkey & KEYC_MASK_KEY) as key_code;
    if (onlykey > 0x20 as key_code && onlykey < 0x7f as key_code
        || nkey & KEYC_MASK_TYPE
            == (key_code_type::KEYC_TYPE_UNICODE.0 as ::core::ffi::c_int
                as ::core::ffi::c_ulonglong)
                << 32 as ::core::ffi::c_int
            && nkey & KEYC_MASK_KEY > 0x7f as ::core::ffi::c_ulonglong)
        && nkey & KEYC_MASK_MODIFIERS == KEYC_SHIFT
    {
        nkey &= !KEYC_SHIFT;
    }
    if log_get_level() != 0 as ::core::ffi::c_int {
        log_debug(
            b"%s: extended key %.*s is %llx (%s)\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).name,
            *size as ::core::ffi::c_int,
            buf,
            nkey,
            key_string_lookup_key(nkey, 1 as ::core::ffi::c_int),
        );
    }
    *key = nkey;
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn tty_keys_mouse(
    mut tty: *mut tty,
    mut buf: *const ::core::ffi::c_char,
    mut len: size_t,
    mut size: *mut size_t,
    mut m: *mut mouse_event,
) -> ::core::ffi::c_int {
    let mut c: *mut client = (*tty).client;
    let mut i: u_int = 0;
    let mut x: u_int = 0;
    let mut y: u_int = 0;
    let mut b: u_int = 0;
    let mut sgr_b: u_int = 0;
    let mut sgr_type: u_char = 0;
    let mut ch: u_char = 0;
    *size = 0 as size_t;
    sgr_b = 0 as u_int;
    b = sgr_b;
    y = b;
    x = y;
    sgr_type = ' ' as u_char;
    if *buf.offset(0isize) as ::core::ffi::c_int != '\u{1b}' as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    if len == 1 as size_t {
        return 1 as ::core::ffi::c_int;
    }
    if *buf.offset(1isize) as ::core::ffi::c_int != '[' as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    if len == 2 as size_t {
        return 1 as ::core::ffi::c_int;
    }
    if *buf.offset(2isize) as ::core::ffi::c_int == 'M' as ::core::ffi::c_int {
        *size = 3 as size_t;
        i = 0 as u_int;
        while i < 3 as u_int {
            if len <= *size {
                return 1 as ::core::ffi::c_int;
            }
            let c2rust_fresh0 = *size;
            *size = (*size).wrapping_add(1);
            ch = *buf.offset(c2rust_fresh0 as isize) as u_char;
            if i == 0 as u_int {
                b = ch as u_int;
            } else if i == 1 as u_int {
                x = ch as u_int;
            } else {
                y = ch as u_int;
            }
            i = i.wrapping_add(1);
        }
        log_debug(
            b"%s: mouse input: %.*s\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).name,
            *size as ::core::ffi::c_int,
            buf,
        );
        if b < MOUSE_PARAM_BTN_OFF as u_int
            || x < MOUSE_PARAM_POS_OFF as u_int
            || y < MOUSE_PARAM_POS_OFF as u_int
        {
            return -2 as ::core::ffi::c_int;
        }
        b = b.wrapping_sub(MOUSE_PARAM_BTN_OFF as u_int);
        x = x.wrapping_sub(MOUSE_PARAM_POS_OFF as u_int);
        y = y.wrapping_sub(MOUSE_PARAM_POS_OFF as u_int);
    } else if *buf.offset(2isize) as ::core::ffi::c_int == '<' as ::core::ffi::c_int {
        *size = 3 as size_t;
        loop {
            if len <= *size {
                return 1 as ::core::ffi::c_int;
            }
            let c2rust_fresh1 = *size;
            *size = (*size).wrapping_add(1);
            ch = *buf.offset(c2rust_fresh1 as isize) as u_char;
            if ch as ::core::ffi::c_int == ';' as ::core::ffi::c_int {
                break;
            }
            if (ch as ::core::ffi::c_int) < '0' as ::core::ffi::c_int
                || ch as ::core::ffi::c_int > '9' as ::core::ffi::c_int
            {
                return -1 as ::core::ffi::c_int;
            }
            sgr_b = (10 as u_int)
                .wrapping_mul(sgr_b)
                .wrapping_add((ch as ::core::ffi::c_int - '0' as ::core::ffi::c_int) as u_int);
        }
        loop {
            if len <= *size {
                return 1 as ::core::ffi::c_int;
            }
            let c2rust_fresh2 = *size;
            *size = (*size).wrapping_add(1);
            ch = *buf.offset(c2rust_fresh2 as isize) as u_char;
            if ch as ::core::ffi::c_int == ';' as ::core::ffi::c_int {
                break;
            }
            if (ch as ::core::ffi::c_int) < '0' as ::core::ffi::c_int
                || ch as ::core::ffi::c_int > '9' as ::core::ffi::c_int
            {
                return -1 as ::core::ffi::c_int;
            }
            x = (10 as u_int)
                .wrapping_mul(x)
                .wrapping_add((ch as ::core::ffi::c_int - '0' as ::core::ffi::c_int) as u_int);
        }
        loop {
            if len <= *size {
                return 1 as ::core::ffi::c_int;
            }
            let c2rust_fresh3 = *size;
            *size = (*size).wrapping_add(1);
            ch = *buf.offset(c2rust_fresh3 as isize) as u_char;
            if ch as ::core::ffi::c_int == 'M' as ::core::ffi::c_int
                || ch as ::core::ffi::c_int == 'm' as ::core::ffi::c_int
            {
                break;
            }
            if (ch as ::core::ffi::c_int) < '0' as ::core::ffi::c_int
                || ch as ::core::ffi::c_int > '9' as ::core::ffi::c_int
            {
                return -1 as ::core::ffi::c_int;
            }
            y = (10 as u_int)
                .wrapping_mul(y)
                .wrapping_add((ch as ::core::ffi::c_int - '0' as ::core::ffi::c_int) as u_int);
        }
        log_debug(
            b"%s: mouse input (SGR): %.*s\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).name,
            *size as ::core::ffi::c_int,
            buf,
        );
        if x < 1 as u_int || y < 1 as u_int {
            return -2 as ::core::ffi::c_int;
        }
        x = x.wrapping_sub(1);
        y = y.wrapping_sub(1);
        b = sgr_b;
        sgr_type = ch;
        if sgr_type as ::core::ffi::c_int == 'm' as ::core::ffi::c_int {
            b = 3 as u_int;
        }
        if sgr_type as ::core::ffi::c_int == 'm' as ::core::ffi::c_int
            && (sgr_b & MOUSE_MASK_BUTTONS as u_int == MOUSE_WHEEL_UP as u_int
                || sgr_b & MOUSE_MASK_BUTTONS as u_int == MOUSE_WHEEL_DOWN as u_int)
        {
            return -2 as ::core::ffi::c_int;
        }
    } else {
        return -1 as ::core::ffi::c_int;
    }
    (*m).lx = (*tty).mouse_last_x;
    (*m).x = x;
    (*m).ly = (*tty).mouse_last_y;
    (*m).y = y;
    (*m).lb = (*tty).mouse_last_b;
    (*m).b = b;
    (*m).sgr_type = sgr_type as u_int;
    (*m).sgr_b = sgr_b;
    (*tty).mouse_last_x = x;
    (*tty).mouse_last_y = y;
    (*tty).mouse_last_b = b;
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn tty_keys_clipboard(
    mut tty: *mut tty,
    mut buf: *const ::core::ffi::c_char,
    mut len: size_t,
    mut size: *mut size_t,
) -> ::core::ffi::c_int {
    let mut c: *mut client = (*tty).client;
    let mut end: size_t = 0;
    let mut terminator: size_t = 0 as size_t;
    let mut needed: size_t = 0;
    let mut copy: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut out: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut clip: ::core::ffi::c_char = 0 as ::core::ffi::c_char;
    let mut outlen: ::core::ffi::c_int = 0;
    let mut cd: input_request_clipboard_data = input_request_clipboard_data {
        buf: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        len: 0,
        clip: 0,
    };
    *size = 0 as size_t;
    if *buf.offset(0isize) as ::core::ffi::c_int != '\u{1b}' as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    if len == 1 as size_t {
        return 1 as ::core::ffi::c_int;
    }
    if *buf.offset(1isize) as ::core::ffi::c_int != ']' as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    if len == 2 as size_t {
        return 1 as ::core::ffi::c_int;
    }
    if *buf.offset(2isize) as ::core::ffi::c_int != '5' as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    if len == 3 as size_t {
        return 1 as ::core::ffi::c_int;
    }
    if *buf.offset(3isize) as ::core::ffi::c_int != '2' as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    if len == 4 as size_t {
        return 1 as ::core::ffi::c_int;
    }
    if *buf.offset(4isize) as ::core::ffi::c_int != ';' as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    if len == 5 as size_t {
        return 1 as ::core::ffi::c_int;
    }
    end = 5 as size_t;
    while end < len {
        if *buf.offset(end as isize) as ::core::ffi::c_int == '\u{7}' as ::core::ffi::c_int {
            terminator = 1 as size_t;
            break;
        } else if end > 5 as size_t
            && *buf.offset(end.wrapping_sub(1 as size_t) as isize) as ::core::ffi::c_int
                == '\u{1b}' as ::core::ffi::c_int
            && *buf.offset(end as isize) as ::core::ffi::c_int == '\\' as ::core::ffi::c_int
        {
            terminator = 2 as size_t;
            break;
        } else {
            end = end.wrapping_add(1);
        }
    }
    if end == len {
        return 1 as ::core::ffi::c_int;
    }
    *size = end.wrapping_add(1 as size_t);
    buf = buf.offset(5 as ::core::ffi::c_int as isize);
    end = end.wrapping_sub(5 as size_t);
    end = end.wrapping_sub(terminator.wrapping_sub(1 as size_t));
    if end >= 2 as size_t
        && *buf.offset(0isize) as ::core::ffi::c_int != ';' as ::core::ffi::c_int
        && *buf.offset(1isize) as ::core::ffi::c_int == ';' as ::core::ffi::c_int
    {
        clip = *buf.offset(0isize);
    }
    while end != 0 as size_t && *buf as ::core::ffi::c_int != ';' as ::core::ffi::c_int {
        buf = buf.offset(1);
        end = end.wrapping_sub(1);
    }
    if end == 0 as size_t || end == 1 as size_t {
        return 0 as ::core::ffi::c_int;
    }
    buf = buf.offset(1);
    end = end.wrapping_sub(1);
    copy = xmalloc(end.wrapping_add(1 as size_t)) as *mut ::core::ffi::c_char;
    memcpy(
        copy as *mut ::core::ffi::c_void,
        buf as *const ::core::ffi::c_void,
        end,
    );
    *copy.offset(end as isize) = '\0' as ::core::ffi::c_char;
    needed = end
        .wrapping_add(3 as size_t)
        .wrapping_div(4 as size_t)
        .wrapping_mul(3 as size_t);
    if needed == 0 as size_t {
        free(copy as *mut ::core::ffi::c_void);
        return 0 as ::core::ffi::c_int;
    }
    out = xmalloc(needed) as *mut ::core::ffi::c_char;
    outlen = __b64_pton(copy, out as *mut ::core::ffi::c_uchar, needed);
    if outlen == -1 as ::core::ffi::c_int {
        free(out as *mut ::core::ffi::c_void);
        free(copy as *mut ::core::ffi::c_void);
        return 0 as ::core::ffi::c_int;
    }
    free(copy as *mut ::core::ffi::c_void);
    log_debug(
        b"%s: %.*s\0".as_ptr() as *const ::core::ffi::c_char,
        b"tty_keys_clipboard\0".as_ptr() as *const ::core::ffi::c_char,
        outlen,
        out,
    );
    cd.buf = out;
    cd.len = outlen as size_t;
    cd.clip = clip;
    input_request_reply(
        c,
        input_request_type::INPUT_REQUEST_CLIPBOARD,
        &raw mut cd as *mut ::core::ffi::c_void,
    );
    if (*tty).flags & TTY_OSC52QUERY != 0 {
        paste_add(
            ::core::ptr::null::<::core::ffi::c_char>(),
            out,
            outlen as size_t,
        );
        out = ::core::ptr::null_mut::<::core::ffi::c_char>();
        tty_cancel_deadline(tty, DeadlineKind::TtyClipboard);
        (*tty).flags &= !TTY_OSC52QUERY;
    }
    free(out as *mut ::core::ffi::c_void);
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn tty_keys_device_attributes(
    mut tty: *mut tty,
    mut buf: *const ::core::ffi::c_char,
    mut len: size_t,
    mut size: *mut size_t,
) -> ::core::ffi::c_int {
    let mut c: *mut client = (*tty).client;
    let mut i: u_int = 0;
    let mut n: u_int = 0 as u_int;
    let mut tmp: [::core::ffi::c_char; 128] = [0; 128];
    let mut endptr: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut p: [::core::ffi::c_char; 32] = [
        0 as ::core::ffi::c_char,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
    ];
    let mut cp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut next: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    *size = 0 as size_t;
    if (*tty).flags & TTY_HAVEDA != 0 {
        return -1 as ::core::ffi::c_int;
    }
    if *buf.offset(0isize) as ::core::ffi::c_int != '\u{1b}' as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    if len == 1 as size_t {
        return 1 as ::core::ffi::c_int;
    }
    if *buf.offset(1isize) as ::core::ffi::c_int != '[' as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    if len == 2 as size_t {
        return 1 as ::core::ffi::c_int;
    }
    if *buf.offset(2isize) as ::core::ffi::c_int != '?' as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    if len == 3 as size_t {
        return 1 as ::core::ffi::c_int;
    }
    i = 0 as u_int;
    while (i as usize) < ::core::mem::size_of::<[::core::ffi::c_char; 128]>() {
        if (3 as u_int).wrapping_add(i) as size_t == len {
            return 1 as ::core::ffi::c_int;
        }
        if *buf.offset((3 as u_int).wrapping_add(i) as isize) as ::core::ffi::c_int
            >= 'a' as ::core::ffi::c_int
            && *buf.offset((3 as u_int).wrapping_add(i) as isize) as ::core::ffi::c_int
                <= 'z' as ::core::ffi::c_int
        {
            break;
        }
        tmp[i as usize] = *buf.offset((3 as u_int).wrapping_add(i) as isize);
        i = i.wrapping_add(1);
    }
    if i as usize == ::core::mem::size_of::<[::core::ffi::c_char; 128]>() {
        return -1 as ::core::ffi::c_int;
    }
    if *buf.offset((3 as u_int).wrapping_add(i) as isize) as ::core::ffi::c_int
        != 'c' as ::core::ffi::c_int
    {
        return -1 as ::core::ffi::c_int;
    }
    tmp[i as usize] = '\0' as ::core::ffi::c_char;
    *size = (4 as u_int).wrapping_add(i) as size_t;
    cp = &raw mut tmp as *mut ::core::ffi::c_char;
    loop {
        next = strsep(&raw mut cp, b";\0".as_ptr() as *const ::core::ffi::c_char);
        if next.is_null() {
            break;
        }
        p[n as usize] =
            strtoul(next, &raw mut endptr, 10 as ::core::ffi::c_int) as ::core::ffi::c_char;
        if *endptr as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
            p[n as usize] = 0 as ::core::ffi::c_char;
        }
        n = n.wrapping_add(1);
        if n as usize
            == ::core::mem::size_of::<[::core::ffi::c_char; 32]>()
                .wrapping_div(::core::mem::size_of::<::core::ffi::c_char>())
        {
            break;
        }
    }
    match p[0usize] as ::core::ffi::c_int {
        61 | 62 | 63 | 64 | 65 => {
            i = 1 as u_int;
            while i < n {
                log_debug(
                    b"%s: DA feature: %d\0".as_ptr() as *const ::core::ffi::c_char,
                    (*c).name,
                    p[i as usize] as ::core::ffi::c_int,
                );
                if p[i as usize] as ::core::ffi::c_int == 4 as ::core::ffi::c_int {
                    tty_parse_client_features(
                        c,
                        b"sixel\0".as_ptr() as *const ::core::ffi::c_char,
                        b",\0".as_ptr() as *const ::core::ffi::c_char,
                    );
                }
                if p[i as usize] as ::core::ffi::c_int == 21 as ::core::ffi::c_int {
                    tty_parse_client_features(
                        c,
                        b"margins\0".as_ptr() as *const ::core::ffi::c_char,
                        b",\0".as_ptr() as *const ::core::ffi::c_char,
                    );
                }
                if p[i as usize] as ::core::ffi::c_int == 28 as ::core::ffi::c_int {
                    tty_parse_client_features(
                        c,
                        b"rectfill\0".as_ptr() as *const ::core::ffi::c_char,
                        b",\0".as_ptr() as *const ::core::ffi::c_char,
                    );
                }
                if p[i as usize] as ::core::ffi::c_int == 52 as ::core::ffi::c_int {
                    tty_parse_client_features(
                        c,
                        b"clipboard\0".as_ptr() as *const ::core::ffi::c_char,
                        b",\0".as_ptr() as *const ::core::ffi::c_char,
                    );
                }
                i = i.wrapping_add(1);
            }
        }
        _ => {}
    }
    log_debug(
        b"%s: received primary DA %.*s\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        *size as ::core::ffi::c_int,
        buf,
    );
    tty_update_features(tty);
    (*tty).flags |= TTY_HAVEDA;
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn tty_keys_sync(
    mut tty: *mut tty,
    mut buf: *const ::core::ffi::c_char,
    mut len: size_t,
    mut size: *mut size_t,
) -> ::core::ffi::c_int {
    let mut c: *mut client = (*tty).client;
    static mut prefix: [::core::ffi::c_char; 9] =
        unsafe { ::core::mem::transmute::<[u8; 9], [::core::ffi::c_char; 9]>(*b"\x1B[?2026;\0") };
    let mut i: size_t = 0;
    let mut status: ::core::ffi::c_int = 0;
    *size = 0 as size_t;
    if (*tty).flags & TTY_HAVESYNC != 0 {
        return -1 as ::core::ffi::c_int;
    }
    i = 0 as size_t;
    while i < ::core::mem::size_of::<[::core::ffi::c_char; 9]>().wrapping_sub(1usize) {
        if i == len {
            return 1 as ::core::ffi::c_int;
        }
        if *buf.offset(i as isize) as ::core::ffi::c_int != prefix[i] as ::core::ffi::c_int {
            return -1 as ::core::ffi::c_int;
        }
        i = i.wrapping_add(1);
    }
    if i == len {
        return 1 as ::core::ffi::c_int;
    }
    if (*buf.offset(i as isize) as ::core::ffi::c_int) < '0' as ::core::ffi::c_int
        || *buf.offset(i as isize) as ::core::ffi::c_int > '4' as ::core::ffi::c_int
    {
        return -1 as ::core::ffi::c_int;
    }
    let c2rust_fresh4 = i;
    i = i.wrapping_add(1);
    status = *buf.offset(c2rust_fresh4 as isize) as ::core::ffi::c_int - '0' as ::core::ffi::c_int;
    if i == len {
        return 1 as ::core::ffi::c_int;
    }
    let c2rust_fresh5 = i;
    i = i.wrapping_add(1);
    if *buf.offset(c2rust_fresh5 as isize) as ::core::ffi::c_int != '$' as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    if i == len {
        return 1 as ::core::ffi::c_int;
    }
    let c2rust_fresh6 = i;
    i = i.wrapping_add(1);
    if *buf.offset(c2rust_fresh6 as isize) as ::core::ffi::c_int != 'y' as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    *size = i;
    if status == 1 as ::core::ffi::c_int
        || status == 2 as ::core::ffi::c_int
        || status == 3 as ::core::ffi::c_int
    {
        tty_parse_client_features(
            c,
            b"sync\0".as_ptr() as *const ::core::ffi::c_char,
            b",\0".as_ptr() as *const ::core::ffi::c_char,
        );
        tty_update_features(tty);
    }
    log_debug(
        b"%s: received DECRPM %.*s\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        *size as ::core::ffi::c_int,
        buf,
    );
    (*tty).flags |= TTY_HAVESYNC;
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn tty_keys_device_attributes2(
    mut tty: *mut tty,
    mut buf: *const ::core::ffi::c_char,
    mut len: size_t,
    mut size: *mut size_t,
) -> ::core::ffi::c_int {
    let mut c: *mut client = (*tty).client;
    let mut i: u_int = 0;
    let mut n: u_int = 0 as u_int;
    let mut tmp: [::core::ffi::c_char; 128] = [0; 128];
    let mut endptr: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut p: [::core::ffi::c_char; 32] = [
        0 as ::core::ffi::c_char,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
    ];
    let mut cp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut next: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    *size = 0 as size_t;
    if (*tty).flags & TTY_HAVEDA2 != 0 {
        return -1 as ::core::ffi::c_int;
    }
    if *buf.offset(0isize) as ::core::ffi::c_int != '\u{1b}' as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    if len == 1 as size_t {
        return 1 as ::core::ffi::c_int;
    }
    if *buf.offset(1isize) as ::core::ffi::c_int != '[' as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    if len == 2 as size_t {
        return 1 as ::core::ffi::c_int;
    }
    if *buf.offset(2isize) as ::core::ffi::c_int != '>' as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    if len == 3 as size_t {
        return 1 as ::core::ffi::c_int;
    }
    i = 0 as u_int;
    while (i as usize) < ::core::mem::size_of::<[::core::ffi::c_char; 128]>() {
        if (3 as u_int).wrapping_add(i) as size_t == len {
            return 1 as ::core::ffi::c_int;
        }
        if *buf.offset((3 as u_int).wrapping_add(i) as isize) as ::core::ffi::c_int
            >= 'a' as ::core::ffi::c_int
            && *buf.offset((3 as u_int).wrapping_add(i) as isize) as ::core::ffi::c_int
                <= 'z' as ::core::ffi::c_int
        {
            break;
        }
        tmp[i as usize] = *buf.offset((3 as u_int).wrapping_add(i) as isize);
        i = i.wrapping_add(1);
    }
    if i as usize == ::core::mem::size_of::<[::core::ffi::c_char; 128]>() {
        return -1 as ::core::ffi::c_int;
    }
    if *buf.offset((3 as u_int).wrapping_add(i) as isize) as ::core::ffi::c_int
        != 'c' as ::core::ffi::c_int
    {
        return -1 as ::core::ffi::c_int;
    }
    tmp[i as usize] = '\0' as ::core::ffi::c_char;
    *size = (4 as u_int).wrapping_add(i) as size_t;
    cp = &raw mut tmp as *mut ::core::ffi::c_char;
    loop {
        next = strsep(&raw mut cp, b";\0".as_ptr() as *const ::core::ffi::c_char);
        if next.is_null() {
            break;
        }
        p[n as usize] =
            strtoul(next, &raw mut endptr, 10 as ::core::ffi::c_int) as ::core::ffi::c_char;
        if *endptr as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
            p[n as usize] = 0 as ::core::ffi::c_char;
        }
        n = n.wrapping_add(1);
        if n as usize
            == ::core::mem::size_of::<[::core::ffi::c_char; 32]>()
                .wrapping_div(::core::mem::size_of::<::core::ffi::c_char>())
        {
            break;
        }
    }
    match p[0usize] as ::core::ffi::c_int {
        77 => {
            tty_default_features(
                c,
                b"mintty\0".as_ptr() as *const ::core::ffi::c_char,
                0 as u_int,
            );
        }
        84 => {
            tty_default_features(
                c,
                b"tmux\0".as_ptr() as *const ::core::ffi::c_char,
                0 as u_int,
            );
        }
        85 => {
            tty_default_features(
                c,
                b"rxvt-unicode\0".as_ptr() as *const ::core::ffi::c_char,
                0 as u_int,
            );
        }
        _ => {}
    }
    log_debug(
        b"%s: received secondary DA %.*s\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        *size as ::core::ffi::c_int,
        buf,
    );
    tty_update_features(tty);
    (*tty).flags |= TTY_HAVEDA2;
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn tty_keys_extended_device_attributes(
    mut tty: *mut tty,
    mut buf: *const ::core::ffi::c_char,
    mut len: size_t,
    mut size: *mut size_t,
) -> ::core::ffi::c_int {
    let mut c: *mut client = (*tty).client;
    let mut i: u_int = 0;
    let mut tmp: [::core::ffi::c_char; 128] = [0; 128];
    *size = 0 as size_t;
    if (*tty).flags & TTY_HAVEXDA != 0 {
        return -1 as ::core::ffi::c_int;
    }
    if *buf.offset(0isize) as ::core::ffi::c_int != '\u{1b}' as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    if len == 1 as size_t {
        return 1 as ::core::ffi::c_int;
    }
    if *buf.offset(1isize) as ::core::ffi::c_int != 'P' as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    if len == 2 as size_t {
        return 1 as ::core::ffi::c_int;
    }
    if *buf.offset(2isize) as ::core::ffi::c_int != '>' as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    if len == 3 as size_t {
        return 1 as ::core::ffi::c_int;
    }
    if *buf.offset(3isize) as ::core::ffi::c_int != '|' as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    if len == 4 as size_t {
        return 1 as ::core::ffi::c_int;
    }
    i = 0 as u_int;
    while (i as usize) < ::core::mem::size_of::<[::core::ffi::c_char; 128]>().wrapping_sub(1usize) {
        if (4 as u_int).wrapping_add(i) as size_t == len {
            return 1 as ::core::ffi::c_int;
        }
        if *buf.offset((4 as u_int).wrapping_add(i).wrapping_sub(1 as u_int) as isize)
            as ::core::ffi::c_int
            == '\u{1b}' as ::core::ffi::c_int
            && *buf.offset((4 as u_int).wrapping_add(i) as isize) as ::core::ffi::c_int
                == '\\' as ::core::ffi::c_int
        {
            break;
        }
        tmp[i as usize] = *buf.offset((4 as u_int).wrapping_add(i) as isize);
        i = i.wrapping_add(1);
    }
    if i as usize == ::core::mem::size_of::<[::core::ffi::c_char; 128]>().wrapping_sub(1usize) {
        return -1 as ::core::ffi::c_int;
    }
    *size = (5 as u_int).wrapping_add(i) as size_t;
    if i == 0 as u_int {
        return 0 as ::core::ffi::c_int;
    }
    tmp[i.wrapping_sub(1 as u_int) as usize] = '\0' as ::core::ffi::c_char;
    if strncmp(
        &raw mut tmp as *mut ::core::ffi::c_char,
        b"iTerm2 \0".as_ptr() as *const ::core::ffi::c_char,
        7 as size_t,
    ) == 0 as ::core::ffi::c_int
    {
        tty_default_features(
            c,
            b"iTerm2\0".as_ptr() as *const ::core::ffi::c_char,
            0 as u_int,
        );
    } else if strncmp(
        &raw mut tmp as *mut ::core::ffi::c_char,
        b"tmux \0".as_ptr() as *const ::core::ffi::c_char,
        5 as size_t,
    ) == 0 as ::core::ffi::c_int
    {
        tty_default_features(
            c,
            b"tmux\0".as_ptr() as *const ::core::ffi::c_char,
            0 as u_int,
        );
    } else if strncmp(
        &raw mut tmp as *mut ::core::ffi::c_char,
        b"XTerm(\0".as_ptr() as *const ::core::ffi::c_char,
        6 as size_t,
    ) == 0 as ::core::ffi::c_int
    {
        tty_default_features(
            c,
            b"XTerm\0".as_ptr() as *const ::core::ffi::c_char,
            0 as u_int,
        );
    } else if strncmp(
        &raw mut tmp as *mut ::core::ffi::c_char,
        b"mintty \0".as_ptr() as *const ::core::ffi::c_char,
        7 as size_t,
    ) == 0 as ::core::ffi::c_int
    {
        tty_default_features(
            c,
            b"mintty\0".as_ptr() as *const ::core::ffi::c_char,
            0 as u_int,
        );
    } else if strncmp(
        &raw mut tmp as *mut ::core::ffi::c_char,
        b"foot(\0".as_ptr() as *const ::core::ffi::c_char,
        5 as size_t,
    ) == 0 as ::core::ffi::c_int
    {
        tty_default_features(
            c,
            b"foot\0".as_ptr() as *const ::core::ffi::c_char,
            0 as u_int,
        );
    } else if strncmp(
        &raw mut tmp as *mut ::core::ffi::c_char,
        b"WezTerm \0".as_ptr() as *const ::core::ffi::c_char,
        7 as size_t,
    ) == 0 as ::core::ffi::c_int
    {
        tty_default_features(
            c,
            b"WezTerm\0".as_ptr() as *const ::core::ffi::c_char,
            0 as u_int,
        );
    } else if strncmp(
        &raw mut tmp as *mut ::core::ffi::c_char,
        b"ghostty \0".as_ptr() as *const ::core::ffi::c_char,
        8 as size_t,
    ) == 0 as ::core::ffi::c_int
    {
        tty_default_features(
            c,
            b"ghostty\0".as_ptr() as *const ::core::ffi::c_char,
            0 as u_int,
        );
    } else if strncmp(
        &raw mut tmp as *mut ::core::ffi::c_char,
        b"Rio \0".as_ptr() as *const ::core::ffi::c_char,
        4 as size_t,
    ) == 0 as ::core::ffi::c_int
    {
        tty_default_features(
            c,
            b"Rio\0".as_ptr() as *const ::core::ffi::c_char,
            0 as u_int,
        );
    }
    log_debug(
        b"%s: received extended DA %.*s\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        *size as ::core::ffi::c_int,
        buf,
    );
    free((*c).term_type as *mut ::core::ffi::c_void);
    (*c).term_type = xstrdup(&raw mut tmp as *mut ::core::ffi::c_char);
    tty_update_features(tty);
    (*tty).flags |= TTY_HAVEXDA;
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_keys_colours(
    mut tty: *mut tty,
    mut buf: *const ::core::ffi::c_char,
    mut len: size_t,
    mut size: *mut size_t,
    mut fg: *mut ::core::ffi::c_int,
    mut bg: *mut ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut c: *mut client = (*tty).client;
    let mut i: u_int = 0;
    let mut tmp: [::core::ffi::c_char; 128] = [0; 128];
    let mut n: ::core::ffi::c_int = 0;
    *size = 0 as size_t;
    if *buf.offset(0isize) as ::core::ffi::c_int != '\u{1b}' as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    if len == 1 as size_t {
        return 1 as ::core::ffi::c_int;
    }
    if *buf.offset(1isize) as ::core::ffi::c_int != ']' as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    if len == 2 as size_t {
        return 1 as ::core::ffi::c_int;
    }
    if *buf.offset(2isize) as ::core::ffi::c_int != '1' as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    if len == 3 as size_t {
        return 1 as ::core::ffi::c_int;
    }
    if *buf.offset(3isize) as ::core::ffi::c_int != '0' as ::core::ffi::c_int
        && *buf.offset(3isize) as ::core::ffi::c_int != '1' as ::core::ffi::c_int
    {
        return -1 as ::core::ffi::c_int;
    }
    if len == 4 as size_t {
        return 1 as ::core::ffi::c_int;
    }
    if *buf.offset(4isize) as ::core::ffi::c_int != ';' as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    if len == 5 as size_t {
        return 1 as ::core::ffi::c_int;
    }
    i = 0 as u_int;
    while (i as usize) < ::core::mem::size_of::<[::core::ffi::c_char; 128]>().wrapping_sub(1usize) {
        if (5 as u_int).wrapping_add(i) as size_t == len {
            return 1 as ::core::ffi::c_int;
        }
        if *buf.offset((5 as u_int).wrapping_add(i).wrapping_sub(1 as u_int) as isize)
            as ::core::ffi::c_int
            == '\u{1b}' as ::core::ffi::c_int
            && *buf.offset((5 as u_int).wrapping_add(i) as isize) as ::core::ffi::c_int
                == '\\' as ::core::ffi::c_int
        {
            break;
        }
        if *buf.offset((5 as u_int).wrapping_add(i) as isize) as ::core::ffi::c_int
            == '\u{7}' as ::core::ffi::c_int
        {
            break;
        }
        tmp[i as usize] = *buf.offset((5 as u_int).wrapping_add(i) as isize);
        i = i.wrapping_add(1);
    }
    if i as usize == ::core::mem::size_of::<[::core::ffi::c_char; 128]>().wrapping_sub(1usize) {
        return -1 as ::core::ffi::c_int;
    }
    *size = (6 as u_int).wrapping_add(i) as size_t;
    if i == 0 as u_int {
        return 0 as ::core::ffi::c_int;
    }
    if tmp[i.wrapping_sub(1 as u_int) as usize] as ::core::ffi::c_int
        == '\u{1b}' as ::core::ffi::c_int
    {
        tmp[i.wrapping_sub(1 as u_int) as usize] = '\0' as ::core::ffi::c_char;
    } else {
        tmp[i as usize] = '\0' as ::core::ffi::c_char;
    }
    n = colour_parseX11(&raw mut tmp as *mut ::core::ffi::c_char);
    if n != -1 as ::core::ffi::c_int
        && *buf.offset(3isize) as ::core::ffi::c_int == '0' as ::core::ffi::c_int
    {
        if !c.is_null() {
            log_debug(
                b"%s fg is %s\0".as_ptr() as *const ::core::ffi::c_char,
                (*c).name,
                colour_tostring(n),
            );
        } else {
            log_debug(
                b"fg is %s\0".as_ptr() as *const ::core::ffi::c_char,
                colour_tostring(n),
            );
        }
        *fg = n;
        (*tty).flags &= !TTY_WAITFG;
    } else if n != -1 as ::core::ffi::c_int {
        if !c.is_null() {
            log_debug(
                b"%s bg is %s\0".as_ptr() as *const ::core::ffi::c_char,
                (*c).name,
                colour_tostring(n),
            );
        } else {
            log_debug(
                b"bg is %s\0".as_ptr() as *const ::core::ffi::c_char,
                colour_tostring(n),
            );
        }
        *bg = n;
        (*tty).flags &= !TTY_WAITBG;
    }
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn tty_keys_palette(
    mut tty: *mut tty,
    mut buf: *const ::core::ffi::c_char,
    mut len: size_t,
    mut size: *mut size_t,
) -> ::core::ffi::c_int {
    let mut c: *mut client = (*tty).client;
    let mut i: u_int = 0;
    let mut tmp: [::core::ffi::c_char; 128] = [0; 128];
    let mut endptr: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut idx: ::core::ffi::c_int = 0;
    let mut pd: input_request_palette_data = input_request_palette_data { idx: 0, c: 0 };
    *size = 0 as size_t;
    if *buf.offset(0isize) as ::core::ffi::c_int != '\u{1b}' as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    if len == 1 as size_t {
        return 1 as ::core::ffi::c_int;
    }
    if *buf.offset(1isize) as ::core::ffi::c_int != ']' as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    if len == 2 as size_t {
        return 1 as ::core::ffi::c_int;
    }
    if *buf.offset(2isize) as ::core::ffi::c_int != '4' as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    if len == 3 as size_t {
        return 1 as ::core::ffi::c_int;
    }
    if *buf.offset(3isize) as ::core::ffi::c_int != ';' as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    if len == 4 as size_t {
        return 1 as ::core::ffi::c_int;
    }
    i = 0 as u_int;
    while (i as usize) < ::core::mem::size_of::<[::core::ffi::c_char; 128]>().wrapping_sub(1usize) {
        if (4 as u_int).wrapping_add(i) as size_t == len {
            return 1 as ::core::ffi::c_int;
        }
        if *buf.offset((4 as u_int).wrapping_add(i).wrapping_sub(1 as u_int) as isize)
            as ::core::ffi::c_int
            == '\u{1b}' as ::core::ffi::c_int
            && *buf.offset((4 as u_int).wrapping_add(i) as isize) as ::core::ffi::c_int
                == '\\' as ::core::ffi::c_int
        {
            break;
        }
        if *buf.offset((4 as u_int).wrapping_add(i) as isize) as ::core::ffi::c_int
            == '\u{7}' as ::core::ffi::c_int
        {
            break;
        }
        tmp[i as usize] = *buf.offset((4 as u_int).wrapping_add(i) as isize);
        i = i.wrapping_add(1);
    }
    if i as usize == ::core::mem::size_of::<[::core::ffi::c_char; 128]>().wrapping_sub(1usize) {
        return -1 as ::core::ffi::c_int;
    }
    *size = (5 as u_int).wrapping_add(i) as size_t;
    if i == 0 as u_int {
        return 0 as ::core::ffi::c_int;
    }
    if tmp[i.wrapping_sub(1 as u_int) as usize] as ::core::ffi::c_int
        == '\u{1b}' as ::core::ffi::c_int
    {
        tmp[i.wrapping_sub(1 as u_int) as usize] = '\0' as ::core::ffi::c_char;
    } else {
        tmp[i as usize] = '\0' as ::core::ffi::c_char;
    }
    idx = strtol(
        &raw mut tmp as *mut ::core::ffi::c_char,
        &raw mut endptr,
        10 as ::core::ffi::c_int,
    ) as ::core::ffi::c_int;
    if *endptr as ::core::ffi::c_int != ';' as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    if idx < 0 as ::core::ffi::c_int || idx > 255 as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    pd.c = colour_parseX11(endptr.offset(1 as ::core::ffi::c_int as isize));
    if pd.c == -1 as ::core::ffi::c_int {
        return 0 as ::core::ffi::c_int;
    }
    pd.idx = idx;
    input_request_reply(
        c,
        input_request_type::INPUT_REQUEST_PALETTE,
        &raw mut pd as *mut ::core::ffi::c_void,
    );
    return 0 as ::core::ffi::c_int;
}
