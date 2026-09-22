pub use crate::app::server_client::mouse_event;
use crate::platform::libc_bindings::{strchr, strcspn, strlen};
use crate::terminal::grid::{utf8_char, utf8_data};
use crate::terminal::utf8::utf8_state;
use std::collections::BTreeMap;

use crate::config::key_string::{c0_control, key_code_special};
pub use crate::config::key_string::{key_code, key_code_type};
pub use crate::config::options::options;
pub use crate::mux::window::window_pane;
pub use crate::terminal::screen::screen;

use crate::mux::window::window_pane_write_raw;

unsafe extern "C" {
    unsafe fn xcalloc(_: size_t, _: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xstrdup(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    unsafe fn xsnprintf(
        _: *mut ::core::ffi::c_char,
        _: size_t,
        _: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    static mut global_options: *mut options;
    unsafe fn options_get_number(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_longlong;
    unsafe fn cmd_mouse_at(
        _: *mut window_pane,
        _: *mut mouse_event,
        _: *mut u_int,
        _: *mut u_int,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn key_string_lookup_key(
        _: key_code,
        _: ::core::ffi::c_int,
    ) -> *const ::core::ffi::c_char;
    unsafe fn window_pane_is_visible(_: *mut window_pane) -> ::core::ffi::c_int;
    unsafe fn utf8_towc(_: *const utf8_data, _: *mut wchar_t) -> utf8_state;
    unsafe fn utf8_to_data(_: utf8_char, _: *mut utf8_data);
    unsafe fn log_get_level() -> ::core::ffi::c_int;
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
}
pub use crate::platform::libc_bindings::{size_t, u_char, u_int, wchar_t};
#[derive(Copy, Clone)]
#[repr(C)]
pub struct input_key_entry {
    pub key: key_code,
    pub data: *const ::core::ffi::c_char,
}
pub const KEYC_META: ::core::ffi::c_ulonglong = 0x100000000000 as ::core::ffi::c_ulonglong;
pub const KEYC_CTRL: ::core::ffi::c_ulonglong = 0x200000000000 as ::core::ffi::c_ulonglong;
pub const KEYC_SHIFT: ::core::ffi::c_ulonglong = 0x400000000000 as ::core::ffi::c_ulonglong;
pub const KEYC_LITERAL: ::core::ffi::c_ulonglong = 0x1000000000000 as ::core::ffi::c_ulonglong;
pub const KEYC_KEYPAD: ::core::ffi::c_ulonglong = 0x2000000000000 as ::core::ffi::c_ulonglong;
pub const KEYC_CURSOR: ::core::ffi::c_ulonglong = 0x4000000000000 as ::core::ffi::c_ulonglong;
pub const KEYC_IMPLIED_META: ::core::ffi::c_ulonglong = 0x8000000000000 as ::core::ffi::c_ulonglong;
pub const KEYC_BUILD_MODIFIERS: ::core::ffi::c_ulonglong =
    0x10000000000000 as ::core::ffi::c_ulonglong;
pub const KEYC_MASK_TYPE: ::core::ffi::c_ulonglong = 0xff00000000 as ::core::ffi::c_ulonglong;
pub const KEYC_MASK_MODIFIERS: ::core::ffi::c_ulonglong =
    0xff0000000000 as ::core::ffi::c_ulonglong;
pub const KEYC_MASK_FLAGS: ::core::ffi::c_ulonglong = 0xff000000000000 as ::core::ffi::c_ulonglong;
pub const KEYC_MASK_KEY: ::core::ffi::c_ulonglong = 0xffffffffff as ::core::ffi::c_ulonglong;
pub const MODE_KCURSOR: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const MODE_KKEYPAD: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const MODE_MOUSE_STANDARD: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const MODE_MOUSE_BUTTON: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const MODE_MOUSE_UTF8: ::core::ffi::c_int = 0x100 as ::core::ffi::c_int;
pub const MODE_MOUSE_SGR: ::core::ffi::c_int = 0x200 as ::core::ffi::c_int;
pub const MODE_BRACKETPASTE: ::core::ffi::c_int = 0x400 as ::core::ffi::c_int;
pub const MODE_MOUSE_ALL: ::core::ffi::c_int = 0x1000 as ::core::ffi::c_int;
pub const MODE_KEYS_EXTENDED: ::core::ffi::c_int = 32768;
pub const MODE_KEYS_EXTENDED_2: ::core::ffi::c_int = 262144;
pub const ALL_MOUSE_MODES: ::core::ffi::c_int =
    MODE_MOUSE_STANDARD | MODE_MOUSE_BUTTON | MODE_MOUSE_ALL;
pub const MOTION_MOUSE_MODES: ::core::ffi::c_int = MODE_MOUSE_BUTTON | MODE_MOUSE_ALL;
pub const EXTENDED_KEY_MODES: ::core::ffi::c_int = MODE_KEYS_EXTENDED | MODE_KEYS_EXTENDED_2;
pub const MOUSE_PARAM_MAX: ::core::ffi::c_int = 0xff as ::core::ffi::c_int;
pub const MOUSE_PARAM_UTF8_MAX: ::core::ffi::c_int = 0x7ff as ::core::ffi::c_int;
pub const MOUSE_PARAM_BTN_OFF: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const MOUSE_PARAM_POS_OFF: ::core::ffi::c_int = 0x21 as ::core::ffi::c_int;
pub const MOUSE_MASK_BUTTONS: ::core::ffi::c_int = 195 as ::core::ffi::c_int;
pub const MOUSE_MASK_DRAG: ::core::ffi::c_int = 32 as ::core::ffi::c_int;
static mut INPUT_KEY_TREE: BTreeMap<key_code, *mut input_key_entry> = BTreeMap::new();
static mut input_key_defaults: [input_key_entry; 85] = [
    input_key_entry {
        key: key_code_special::KEYC_PASTE_START.0 as key_code,
        data: b"\x1B[200~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_PASTE_START.0 as key_code | KEYC_IMPLIED_META,
        data: b"\x1B[200~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_PASTE_END.0 as key_code,
        data: b"\x1B[201~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_PASTE_END.0 as key_code | KEYC_IMPLIED_META,
        data: b"\x1B[201~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_F1.0 as key_code,
        data: b"\x1BOP\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_F2.0 as key_code,
        data: b"\x1BOQ\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_F3.0 as key_code,
        data: b"\x1BOR\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_F4.0 as key_code,
        data: b"\x1BOS\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_F5.0 as key_code,
        data: b"\x1B[15~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_F6.0 as key_code,
        data: b"\x1B[17~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_F7.0 as key_code,
        data: b"\x1B[18~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_F8.0 as key_code,
        data: b"\x1B[19~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_F9.0 as key_code,
        data: b"\x1B[20~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_F10.0 as key_code,
        data: b"\x1B[21~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_F11.0 as key_code,
        data: b"\x1B[23~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_F12.0 as key_code,
        data: b"\x1B[24~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_IC.0 as key_code,
        data: b"\x1B[2~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_DC.0 as key_code,
        data: b"\x1B[3~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_HOME.0 as key_code,
        data: b"\x1B[1~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_END.0 as key_code,
        data: b"\x1B[4~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_NPAGE.0 as key_code,
        data: b"\x1B[6~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_PPAGE.0 as key_code,
        data: b"\x1B[5~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_BTAB.0 as key_code,
        data: b"\x1B[Z\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_UP.0 as key_code | KEYC_CURSOR,
        data: b"\x1BOA\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_DOWN.0 as key_code | KEYC_CURSOR,
        data: b"\x1BOB\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_RIGHT.0 as key_code | KEYC_CURSOR,
        data: b"\x1BOC\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_LEFT.0 as key_code | KEYC_CURSOR,
        data: b"\x1BOD\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_UP.0 as key_code,
        data: b"\x1B[A\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_DOWN.0 as key_code,
        data: b"\x1B[B\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_RIGHT.0 as key_code,
        data: b"\x1B[C\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_LEFT.0 as key_code,
        data: b"\x1B[D\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_KP_SLASH.0 as key_code | KEYC_KEYPAD,
        data: b"\x1BOo\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_KP_STAR.0 as key_code | KEYC_KEYPAD,
        data: b"\x1BOj\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_KP_MINUS.0 as key_code | KEYC_KEYPAD,
        data: b"\x1BOm\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_KP_SEVEN.0 as key_code | KEYC_KEYPAD,
        data: b"\x1BOw\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_KP_EIGHT.0 as key_code | KEYC_KEYPAD,
        data: b"\x1BOx\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_KP_NINE.0 as key_code | KEYC_KEYPAD,
        data: b"\x1BOy\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_KP_PLUS.0 as key_code | KEYC_KEYPAD,
        data: b"\x1BOk\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_KP_FOUR.0 as key_code | KEYC_KEYPAD,
        data: b"\x1BOt\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_KP_FIVE.0 as key_code | KEYC_KEYPAD,
        data: b"\x1BOu\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_KP_SIX.0 as key_code | KEYC_KEYPAD,
        data: b"\x1BOv\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_KP_ONE.0 as key_code | KEYC_KEYPAD,
        data: b"\x1BOq\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_KP_TWO.0 as key_code | KEYC_KEYPAD,
        data: b"\x1BOr\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_KP_THREE.0 as key_code | KEYC_KEYPAD,
        data: b"\x1BOs\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_KP_ENTER.0 as key_code | KEYC_KEYPAD,
        data: b"\x1BOM\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_KP_ZERO.0 as key_code | KEYC_KEYPAD,
        data: b"\x1BOp\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_KP_PERIOD.0 as key_code | KEYC_KEYPAD,
        data: b"\x1BOn\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_KP_SLASH.0 as key_code,
        data: b"/\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_KP_STAR.0 as key_code,
        data: b"*\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_KP_MINUS.0 as key_code,
        data: b"-\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_KP_SEVEN.0 as key_code,
        data: b"7\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_KP_EIGHT.0 as key_code,
        data: b"8\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_KP_NINE.0 as key_code,
        data: b"9\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_KP_PLUS.0 as key_code,
        data: b"+\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_KP_FOUR.0 as key_code,
        data: b"4\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_KP_FIVE.0 as key_code,
        data: b"5\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_KP_SIX.0 as key_code,
        data: b"6\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_KP_ONE.0 as key_code,
        data: b"1\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_KP_TWO.0 as key_code,
        data: b"2\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_KP_THREE.0 as key_code,
        data: b"3\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_KP_ENTER.0 as key_code,
        data: b"\n\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_KP_ZERO.0 as key_code,
        data: b"0\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_KP_PERIOD.0 as key_code,
        data: b".\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_F1.0 as key_code | KEYC_BUILD_MODIFIERS,
        data: b"\x1B[1;_P\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_F2.0 as key_code | KEYC_BUILD_MODIFIERS,
        data: b"\x1B[1;_Q\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_F3.0 as key_code | KEYC_BUILD_MODIFIERS,
        data: b"\x1B[1;_R\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_F4.0 as key_code | KEYC_BUILD_MODIFIERS,
        data: b"\x1B[1;_S\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_F5.0 as key_code | KEYC_BUILD_MODIFIERS,
        data: b"\x1B[15;_~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_F6.0 as key_code | KEYC_BUILD_MODIFIERS,
        data: b"\x1B[17;_~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_F7.0 as key_code | KEYC_BUILD_MODIFIERS,
        data: b"\x1B[18;_~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_F8.0 as key_code | KEYC_BUILD_MODIFIERS,
        data: b"\x1B[19;_~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_F9.0 as key_code | KEYC_BUILD_MODIFIERS,
        data: b"\x1B[20;_~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_F10.0 as key_code | KEYC_BUILD_MODIFIERS,
        data: b"\x1B[21;_~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_F11.0 as key_code | KEYC_BUILD_MODIFIERS,
        data: b"\x1B[23;_~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_F12.0 as key_code | KEYC_BUILD_MODIFIERS,
        data: b"\x1B[24;_~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_UP.0 as key_code | KEYC_BUILD_MODIFIERS,
        data: b"\x1B[1;_A\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_DOWN.0 as key_code | KEYC_BUILD_MODIFIERS,
        data: b"\x1B[1;_B\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_RIGHT.0 as key_code | KEYC_BUILD_MODIFIERS,
        data: b"\x1B[1;_C\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_LEFT.0 as key_code | KEYC_BUILD_MODIFIERS,
        data: b"\x1B[1;_D\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_HOME.0 as key_code | KEYC_BUILD_MODIFIERS,
        data: b"\x1B[1;_H\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_END.0 as key_code | KEYC_BUILD_MODIFIERS,
        data: b"\x1B[1;_F\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_PPAGE.0 as key_code | KEYC_BUILD_MODIFIERS,
        data: b"\x1B[5;_~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_NPAGE.0 as key_code | KEYC_BUILD_MODIFIERS,
        data: b"\x1B[6;_~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_IC.0 as key_code | KEYC_BUILD_MODIFIERS,
        data: b"\x1B[2;_~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: key_code_special::KEYC_DC.0 as key_code | KEYC_BUILD_MODIFIERS,
        data: b"\x1B[3;_~\0".as_ptr() as *const ::core::ffi::c_char,
    },
];
static mut input_key_modifiers: [key_code; 9] = [
    0 as key_code,
    0 as key_code,
    KEYC_SHIFT,
    KEYC_META | KEYC_IMPLIED_META,
    KEYC_SHIFT | KEYC_META | KEYC_IMPLIED_META,
    KEYC_CTRL,
    KEYC_SHIFT | KEYC_CTRL,
    KEYC_META | KEYC_IMPLIED_META | KEYC_CTRL,
    KEYC_SHIFT | KEYC_META | KEYC_IMPLIED_META | KEYC_CTRL,
];
unsafe extern "C" fn input_key_get(mut key: key_code) -> *mut input_key_entry {
    return (*(&raw mut INPUT_KEY_TREE))
        .get(&key)
        .copied()
        .unwrap_or(::core::ptr::null_mut::<input_key_entry>());
}
unsafe extern "C" fn input_key_split2(mut c: u_int, mut dst: *mut u_char) -> size_t {
    if c > 0x7f as u_int {
        *dst.offset(0isize) = (c >> 6 as ::core::ffi::c_int | 0xc0 as u_int) as u_char;
        *dst.offset(1isize) = (c & 0x3f as u_int | 0x80 as u_int) as u_char;
        return 2 as size_t;
    }
    *dst.offset(0isize) = c as u_char;
    return 1 as size_t;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn input_key_build() {
    let mut ike: *mut input_key_entry = ::core::ptr::null_mut::<input_key_entry>();
    let mut new: *mut input_key_entry = ::core::ptr::null_mut::<input_key_entry>();
    let mut i: u_int = 0;
    let mut j: u_int = 0;
    let mut data: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut key: key_code = 0;
    i = 0 as u_int;
    while (i as usize)
        < ::core::mem::size_of::<[input_key_entry; 85]>()
            .wrapping_div(::core::mem::size_of::<input_key_entry>())
    {
        ike = (&raw mut input_key_defaults as *mut input_key_entry).offset(i as isize);
        if !(*ike).key & KEYC_BUILD_MODIFIERS != 0 {
            let _ = (*(&raw mut INPUT_KEY_TREE)).insert((*ike).key, ike);
        } else {
            j = 2 as u_int;
            while (j as usize)
                < ::core::mem::size_of::<[key_code; 9]>()
                    .wrapping_div(::core::mem::size_of::<key_code>())
            {
                key = ((*ike).key & !KEYC_BUILD_MODIFIERS) as key_code;
                data = xstrdup((*ike).data);
                *data
                    .offset(
                        strcspn(data, b"_\0".as_ptr() as *const ::core::ffi::c_char)
                            as isize,
                    ) = ('0' as u_int).wrapping_add(j) as ::core::ffi::c_char;
                new = xcalloc(1 as size_t, ::core::mem::size_of::<input_key_entry>())
                    as *mut input_key_entry;
                (*new).key = key | input_key_modifiers[j as usize];
                (*new).data = data;
                let _ = (*(&raw mut INPUT_KEY_TREE)).insert((*new).key, new);
                j = j.wrapping_add(1);
            }
        }
        i = i.wrapping_add(1);
    }
    for &ike in (*(&raw mut INPUT_KEY_TREE)).values() {
        log_debug(
            b"%s: 0x%llx (%s) is %s\0".as_ptr() as *const ::core::ffi::c_char,
            b"input_key_build\0".as_ptr() as *const ::core::ffi::c_char,
            (*ike).key,
            key_string_lookup_key((*ike).key, 1 as ::core::ffi::c_int),
            (*ike).data,
        );
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn input_key_pane(
    mut wp: *mut window_pane,
    mut key: key_code,
    mut m: *mut mouse_event,
) -> ::core::ffi::c_int {
    if log_get_level() != 0 as ::core::ffi::c_int {
        log_debug(
            b"writing key 0x%llx (%s) to %%%u\0".as_ptr() as *const ::core::ffi::c_char,
            key,
            key_string_lookup_key(key, 1 as ::core::ffi::c_int),
            (*wp).id.get(),
        );
    }
    if key & KEYC_MASK_KEY == key_code_special::KEYC_MOUSE.0 as ::core::ffi::c_ulonglong
        || key & KEYC_MASK_TYPE
            >= (key_code_type::KEYC_TYPE_MOUSEMOVE.0 as ::core::ffi::c_int
                as ::core::ffi::c_ulonglong)
                << 32 as ::core::ffi::c_int
            && key & KEYC_MASK_TYPE
                <= (key_code_type::KEYC_TYPE_TRIPLECLICK.0 as ::core::ffi::c_int
                    as ::core::ffi::c_ulonglong)
                    << 32 as ::core::ffi::c_int
    {
        if !m.is_null() && (*m).wp != -1 as ::core::ffi::c_int && (*m).wp as u_int == (*wp).id.get()
        {
            input_key_mouse(wp, m);
        }
        return 0 as ::core::ffi::c_int;
    }
    input_key_to((*wp).screen, &mut InputKeyOutput::Pane(wp), key)
}
enum InputKeyOutput<'a> {
    Pane(*mut window_pane),
    Bytes(&'a mut Vec<u8>),
}

unsafe fn input_key_write(
    mut from: *const ::core::ffi::c_char,
    output: &mut InputKeyOutput<'_>,
    mut data: *const ::core::ffi::c_char,
    mut size: size_t,
) {
    log_debug(
        b"%s: %.*s\0".as_ptr() as *const ::core::ffi::c_char,
        from,
        size as ::core::ffi::c_int,
        data,
    );
    match output {
        InputKeyOutput::Pane(wp) => {
            window_pane_write_raw(*wp, data as *const ::core::ffi::c_void, size);
        }
        InputKeyOutput::Bytes(bytes) => {
            bytes.extend_from_slice(::core::slice::from_raw_parts(data.cast::<u8>(), size));
        }
    }
}
unsafe fn input_key_extended(
    output: &mut InputKeyOutput<'_>,
    mut key: key_code,
) -> ::core::ffi::c_int {
    let mut tmp: [::core::ffi::c_char; 64] = [0; 64];
    let mut modifier: ::core::ffi::c_char = 0;
    let mut ud: utf8_data = utf8_data {
        data: [0; 32],
        have: 0,
        size: 0,
        width: 0,
    };
    let mut wc: wchar_t = 0;
    match key & KEYC_MASK_MODIFIERS {
        KEYC_SHIFT => {
            modifier = '2' as ::core::ffi::c_char;
        }
        KEYC_META => {
            modifier = '3' as ::core::ffi::c_char;
        }
        87960930222080 => {
            modifier = '4' as ::core::ffi::c_char;
        }
        KEYC_CTRL => {
            modifier = '5' as ::core::ffi::c_char;
        }
        105553116266496 => {
            modifier = '6' as ::core::ffi::c_char;
        }
        52776558133248 => {
            modifier = '7' as ::core::ffi::c_char;
        }
        123145302310912 => {
            modifier = '8' as ::core::ffi::c_char;
        }
        _ => return -1 as ::core::ffi::c_int,
    }
    if key & KEYC_MASK_TYPE
        == (key_code_type::KEYC_TYPE_UNICODE.0 as ::core::ffi::c_int as ::core::ffi::c_ulonglong)
            << 32 as ::core::ffi::c_int
        && key & KEYC_MASK_KEY > 0x7f as ::core::ffi::c_ulonglong
    {
        utf8_to_data((key & KEYC_MASK_KEY) as utf8_char, &raw mut ud);
        if utf8_towc(&raw mut ud, &raw mut wc).0 == utf8_state::UTF8_DONE.0 {
            key = wc as key_code;
        } else {
            return -1 as ::core::ffi::c_int;
        }
    } else {
        key &= KEYC_MASK_KEY;
    }
    if options_get_number(
        global_options,
        b"extended-keys-format\0".as_ptr() as *const ::core::ffi::c_char,
    ) == 1 as ::core::ffi::c_longlong
    {
        xsnprintf(
            &raw mut tmp as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
            b"\x1B[27;%c;%llu~\0".as_ptr() as *const ::core::ffi::c_char,
            modifier as ::core::ffi::c_int,
            key,
        );
    } else {
        xsnprintf(
            &raw mut tmp as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
            b"\x1B[%llu;%cu\0".as_ptr() as *const ::core::ffi::c_char,
            key,
            modifier as ::core::ffi::c_int,
        );
    }
    input_key_write(
        b"input_key_extended\0".as_ptr() as *const ::core::ffi::c_char,
        output,
        &raw mut tmp as *mut ::core::ffi::c_char,
        strlen(&raw mut tmp as *mut ::core::ffi::c_char),
    );
    return 0 as ::core::ffi::c_int;
}
unsafe fn input_key_vt10x(
    output: &mut InputKeyOutput<'_>,
    mut key: key_code,
) -> ::core::ffi::c_int {
    let mut ud: utf8_data = utf8_data {
        data: [0; 32],
        have: 0,
        size: 0,
        width: 0,
    };
    let mut onlykey: key_code = 0;
    let mut p: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    static mut standard_map: [*const ::core::ffi::c_char; 2] = [
        b"1!9(0)=+;:'\",<.>/-8? 2\0".as_ptr() as *const ::core::ffi::c_char,
        b"119900=+;;'',,..\x1F\x1F\x7F\x7F\0\0\0".as_ptr() as *const ::core::ffi::c_char,
    ];
    log_debug(
        b"%s: key in %llx\0".as_ptr() as *const ::core::ffi::c_char,
        b"input_key_vt10x\0".as_ptr() as *const ::core::ffi::c_char,
        key,
    );
    if key & KEYC_META != 0 {
        input_key_write(
            b"input_key_vt10x\0".as_ptr() as *const ::core::ffi::c_char,
            output,
            b"\x1B\0".as_ptr() as *const ::core::ffi::c_char,
            1 as size_t,
        );
    }
    if key & KEYC_MASK_TYPE
        == (key_code_type::KEYC_TYPE_UNICODE.0 as ::core::ffi::c_int as ::core::ffi::c_ulonglong)
            << 32 as ::core::ffi::c_int
        && key & KEYC_MASK_KEY > 0x7f as ::core::ffi::c_ulonglong
    {
        utf8_to_data(key as utf8_char, &raw mut ud);
        input_key_write(
            b"input_key_vt10x\0".as_ptr() as *const ::core::ffi::c_char,
            output,
            &raw mut ud.data as *mut u_char as *const ::core::ffi::c_char,
            ud.size as size_t,
        );
        return 0 as ::core::ffi::c_int;
    }
    onlykey = (key & KEYC_MASK_KEY) as key_code;
    if onlykey == '\r' as key_code || onlykey == '\n' as key_code || onlykey == '\t' as key_code {
        key &= !KEYC_CTRL;
    }
    if key & KEYC_CTRL != 0 {
        p = strchr(standard_map[0usize], onlykey as ::core::ffi::c_int)
            as *const ::core::ffi::c_char;
        if !p.is_null() {
            key = *standard_map[1usize].offset(p.offset_from(standard_map[0usize]) as isize)
                as key_code;
        } else if onlykey >= '3' as key_code && onlykey <= '7' as key_code {
            key = onlykey.wrapping_sub('\u{18}' as key_code);
        } else if onlykey >= '@' as key_code && onlykey <= '~' as key_code {
            key = onlykey & 0x1f as key_code;
        } else {
            return -1 as ::core::ffi::c_int;
        }
    }
    log_debug(
        b"%s: key out %llx\0".as_ptr() as *const ::core::ffi::c_char,
        b"input_key_vt10x\0".as_ptr() as *const ::core::ffi::c_char,
        key,
    );
    ud.data[0usize] = (key & 0x7f as key_code) as u_char;
    input_key_write(
        b"input_key_vt10x\0".as_ptr() as *const ::core::ffi::c_char,
        output,
        (&raw mut ud.data as *mut u_char).offset(0isize) as *const ::core::ffi::c_char,
        1 as size_t,
    );
    return 0 as ::core::ffi::c_int;
}
unsafe fn input_key_mode1(
    output: &mut InputKeyOutput<'_>,
    mut key: key_code,
) -> ::core::ffi::c_int {
    let mut onlykey: key_code = 0;
    log_debug(
        b"%s: key in %llx\0".as_ptr() as *const ::core::ffi::c_char,
        b"input_key_mode1\0".as_ptr() as *const ::core::ffi::c_char,
        key,
    );
    if key & (KEYC_CTRL | KEYC_META) == KEYC_META {
        return input_key_vt10x(output, key);
    }
    onlykey = (key & KEYC_MASK_KEY) as key_code;
    if key & KEYC_CTRL != 0
        && (onlykey == ' ' as key_code
            || onlykey == '/' as key_code
            || onlykey == '@' as key_code
            || onlykey == '^' as key_code
            || onlykey >= '2' as key_code && onlykey <= '8' as key_code
            || onlykey >= '@' as key_code && onlykey <= '~' as key_code)
    {
        return input_key_vt10x(output, key);
    }
    return -1 as ::core::ffi::c_int;
}
unsafe fn input_key_to(
    mut s: *mut screen,
    output: &mut InputKeyOutput<'_>,
    mut key: key_code,
) -> ::core::ffi::c_int {
    let mut ike: *mut input_key_entry = ::core::ptr::null_mut::<input_key_entry>();
    let mut newkey: key_code = 0;
    let mut ud: utf8_data = utf8_data {
        data: [0; 32],
        have: 0,
        size: 0,
        width: 0,
    };
    if key & KEYC_MASK_KEY == key_code_special::KEYC_MOUSE.0 as ::core::ffi::c_ulonglong
        || key & KEYC_MASK_TYPE
            >= (key_code_type::KEYC_TYPE_MOUSEMOVE.0 as ::core::ffi::c_int
                as ::core::ffi::c_ulonglong)
                << 32 as ::core::ffi::c_int
            && key & KEYC_MASK_TYPE
                <= (key_code_type::KEYC_TYPE_TRIPLECLICK.0 as ::core::ffi::c_int
                    as ::core::ffi::c_ulonglong)
                    << 32 as ::core::ffi::c_int
    {
        return 0 as ::core::ffi::c_int;
    }
    if key & KEYC_LITERAL != 0 {
        ud.data[0usize] = key as u_char;
        input_key_write(
            b"input_key\0".as_ptr() as *const ::core::ffi::c_char,
            output,
            (&raw mut ud.data as *mut u_char).offset(0isize) as *const ::core::ffi::c_char,
            1 as size_t,
        );
        return 0 as ::core::ffi::c_int;
    }
    if key & KEYC_MASK_KEY == key_code_special::KEYC_BSPACE.0 as ::core::ffi::c_ulonglong {
        newkey = options_get_number(
            global_options,
            b"backspace\0".as_ptr() as *const ::core::ffi::c_char,
        ) as key_code;
        log_debug(
            b"%s: key 0x%llx is backspace -> 0x%llx\0".as_ptr() as *const ::core::ffi::c_char,
            b"input_key\0".as_ptr() as *const ::core::ffi::c_char,
            key,
            newkey,
        );
        if key & KEYC_MASK_MODIFIERS == 0 as ::core::ffi::c_ulonglong {
            ud.data[0usize] = 255 as u_char;
            if newkey & KEYC_MASK_MODIFIERS == 0 as ::core::ffi::c_ulonglong {
                ud.data[0usize] = newkey as u_char;
            } else if newkey & KEYC_MASK_MODIFIERS == KEYC_CTRL {
                newkey &= KEYC_MASK_KEY;
                if newkey == '?' as key_code {
                    ud.data[0usize] = 0x7f as u_char;
                } else if newkey >= '@' as key_code && newkey <= '_' as key_code {
                    ud.data[0usize] = newkey.wrapping_sub(0x40 as key_code) as u_char;
                } else if newkey >= 'a' as key_code && newkey <= 'z' as key_code {
                    ud.data[0usize] = newkey.wrapping_sub(0x60 as key_code) as u_char;
                }
            }
            if ud.data[0usize] as ::core::ffi::c_int != 255 as ::core::ffi::c_int {
                input_key_write(
                    b"input_key\0".as_ptr() as *const ::core::ffi::c_char,
                    output,
                    (&raw mut ud.data as *mut u_char).offset(0isize) as *const ::core::ffi::c_char,
                    1 as size_t,
                );
            }
            return 0 as ::core::ffi::c_int;
        }
        key = (newkey | key & (KEYC_MASK_FLAGS | KEYC_MASK_MODIFIERS)) as key_code;
    }
    if key & KEYC_MASK_KEY == key_code_special::KEYC_BTAB.0 as ::core::ffi::c_ulonglong {
        if (*s).mode & MODE_KEYS_EXTENDED_2 != 0 {
            key =
                ('\t' as ::core::ffi::c_ulonglong | key & !KEYC_MASK_KEY | KEYC_SHIFT) as key_code;
        } else {
            key &= !KEYC_MASK_MODIFIERS;
        }
    }
    if key & !KEYC_MASK_KEY == 0 {
        if key == c0_control::C0_HT.0 as ::core::ffi::c_int as key_code
            || key == c0_control::C0_CR.0 as ::core::ffi::c_int as key_code
            || key == c0_control::C0_ESC.0 as ::core::ffi::c_int as key_code
            || key >= 0x20 as key_code && key <= 0x7f as key_code
        {
            ud.data[0usize] = key as u_char;
            input_key_write(
                b"input_key\0".as_ptr() as *const ::core::ffi::c_char,
                output,
                (&raw mut ud.data as *mut u_char).offset(0isize) as *const ::core::ffi::c_char,
                1 as size_t,
            );
            return 0 as ::core::ffi::c_int;
        }
        if key & KEYC_MASK_TYPE
            == (key_code_type::KEYC_TYPE_UNICODE.0 as ::core::ffi::c_int
                as ::core::ffi::c_ulonglong)
                << 32 as ::core::ffi::c_int
            && key & KEYC_MASK_KEY > 0x7f as ::core::ffi::c_ulonglong
        {
            utf8_to_data(key as utf8_char, &raw mut ud);
            input_key_write(
                b"input_key\0".as_ptr() as *const ::core::ffi::c_char,
                output,
                &raw mut ud.data as *mut u_char as *const ::core::ffi::c_char,
                ud.size as size_t,
            );
            return 0 as ::core::ffi::c_int;
        }
    }
    if !(*s).mode & MODE_KKEYPAD != 0 {
        key &= !KEYC_KEYPAD;
    }
    if !(*s).mode & MODE_KCURSOR != 0 {
        key &= !KEYC_CURSOR;
    }
    if ike.is_null() {
        ike = input_key_get(key);
    }
    if ike.is_null() && key & KEYC_META != 0 && !key & KEYC_IMPLIED_META != 0 {
        ike = input_key_get(key & !KEYC_META);
    }
    if ike.is_null() && key & KEYC_CURSOR != 0 {
        ike = input_key_get(key & !KEYC_CURSOR);
    }
    if ike.is_null() && key & KEYC_KEYPAD != 0 {
        ike = input_key_get(key & !KEYC_KEYPAD);
    }
    if !ike.is_null() {
        log_debug(
            b"%s: found key 0x%llx: \"%s\"\0".as_ptr() as *const ::core::ffi::c_char,
            b"input_key\0".as_ptr() as *const ::core::ffi::c_char,
            key,
            (*ike).data,
        );
        if key & KEYC_MASK_TYPE
            == (key_code_type::KEYC_TYPE_FUNCTION.0 as ::core::ffi::c_int
                as ::core::ffi::c_ulonglong)
                << 32 as ::core::ffi::c_int
            && (key & KEYC_MASK_KEY
                == key_code_special::KEYC_PASTE_START.0 as ::core::ffi::c_ulonglong
                || key & KEYC_MASK_KEY
                    == key_code_special::KEYC_PASTE_END.0 as ::core::ffi::c_ulonglong)
            && !(*s).mode & MODE_BRACKETPASTE != 0
        {
            return 0 as ::core::ffi::c_int;
        }
        if key & KEYC_META != 0 && !key & KEYC_IMPLIED_META != 0 {
            input_key_write(
                b"input_key\0".as_ptr() as *const ::core::ffi::c_char,
                output,
                b"\x1B\0".as_ptr() as *const ::core::ffi::c_char,
                1 as size_t,
            );
        }
        input_key_write(
            b"input_key\0".as_ptr() as *const ::core::ffi::c_char,
            output,
            (*ike).data,
            strlen((*ike).data),
        );
        return 0 as ::core::ffi::c_int;
    }
    if key & KEYC_MASK_TYPE
        == (key_code_type::KEYC_TYPE_USER.0 as ::core::ffi::c_int as ::core::ffi::c_ulonglong)
            << 32 as ::core::ffi::c_int
        || key & KEYC_MASK_TYPE
            == (key_code_type::KEYC_TYPE_FUNCTION.0 as ::core::ffi::c_int
                as ::core::ffi::c_ulonglong)
                << 32 as ::core::ffi::c_int
        || (key & KEYC_MASK_KEY == key_code_special::KEYC_MOUSE.0 as ::core::ffi::c_ulonglong
            || key & KEYC_MASK_TYPE
                >= (key_code_type::KEYC_TYPE_MOUSEMOVE.0 as ::core::ffi::c_int
                    as ::core::ffi::c_ulonglong)
                    << 32 as ::core::ffi::c_int
                && key & KEYC_MASK_TYPE
                    <= (key_code_type::KEYC_TYPE_TRIPLECLICK.0 as ::core::ffi::c_int
                        as ::core::ffi::c_ulonglong)
                        << 32 as ::core::ffi::c_int)
    {
        log_debug(
            b"%s: ignoring key 0x%llx\0".as_ptr() as *const ::core::ffi::c_char,
            b"input_key\0".as_ptr() as *const ::core::ffi::c_char,
            key,
        );
        return 0 as ::core::ffi::c_int;
    }
    match (*s).mode & EXTENDED_KEY_MODES {
        MODE_KEYS_EXTENDED_2 => return input_key_extended(output, key),
        MODE_KEYS_EXTENDED => {
            if input_key_mode1(output, key) == -1 as ::core::ffi::c_int {
                return input_key_extended(output, key);
            }
            return 0 as ::core::ffi::c_int;
        }
        _ => return input_key_vt10x(output, key),
    };
}

pub unsafe fn input_key_bytes(s: *mut screen, key: key_code) -> Vec<u8> {
    let mut bytes = Vec::new();
    input_key_to(s, &mut InputKeyOutput::Bytes(&mut bytes), key);
    bytes
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn input_key_get_mouse(
    mut s: *mut screen,
    mut m: *mut mouse_event,
    mut x: u_int,
    mut y: u_int,
    mut rbuf: *mut *const ::core::ffi::c_char,
    mut rlen: *mut size_t,
) -> ::core::ffi::c_int {
    static mut buf: [::core::ffi::c_char; 40] = [0; 40];
    let mut len: size_t = 0;
    *rbuf = ::core::ptr::null::<::core::ffi::c_char>();
    *rlen = 0 as size_t;
    if (*m).b & MOUSE_MASK_DRAG as u_int != 0
        && (*s).mode & MOTION_MOUSE_MODES == 0 as ::core::ffi::c_int
    {
        return 0 as ::core::ffi::c_int;
    }
    if (*s).mode & ALL_MOUSE_MODES == 0 as ::core::ffi::c_int {
        return 0 as ::core::ffi::c_int;
    }
    if (*m).sgr_type != ' ' as u_int {
        if (*m).sgr_b & MOUSE_MASK_DRAG as u_int != 0
            && (*m).sgr_b & MOUSE_MASK_BUTTONS as u_int == 3 as u_int
            && !(*s).mode & MODE_MOUSE_ALL != 0
        {
            return 0 as ::core::ffi::c_int;
        }
    } else if (*m).b & MOUSE_MASK_DRAG as u_int != 0
        && (*m).b & MOUSE_MASK_BUTTONS as u_int == 3 as u_int
        && (*m).lb & MOUSE_MASK_BUTTONS as u_int == 3 as u_int
        && !(*s).mode & MODE_MOUSE_ALL != 0
    {
        return 0 as ::core::ffi::c_int;
    }
    if (*m).sgr_type != ' ' as u_int && (*s).mode & MODE_MOUSE_SGR != 0 {
        len = xsnprintf(
            &raw mut buf as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 40]>(),
            b"\x1B[<%u;%u;%u%c\0".as_ptr() as *const ::core::ffi::c_char,
            (*m).sgr_b,
            x.wrapping_add(1 as u_int),
            y.wrapping_add(1 as u_int),
            (*m).sgr_type,
        ) as size_t;
    } else if (*s).mode & MODE_MOUSE_UTF8 != 0 {
        if (*m).b > (MOUSE_PARAM_UTF8_MAX - MOUSE_PARAM_BTN_OFF) as u_int
            || x > (MOUSE_PARAM_UTF8_MAX - MOUSE_PARAM_POS_OFF) as u_int
            || y > (MOUSE_PARAM_UTF8_MAX - MOUSE_PARAM_POS_OFF) as u_int
        {
            return 0 as ::core::ffi::c_int;
        }
        len = xsnprintf(
            &raw mut buf as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 40]>(),
            b"\x1B[M\0".as_ptr() as *const ::core::ffi::c_char,
        ) as size_t;
        len = len.wrapping_add(input_key_split2(
            (*m).b.wrapping_add(MOUSE_PARAM_BTN_OFF as u_int),
            (&raw mut buf as *mut ::core::ffi::c_char).offset(len as isize) as *mut u_char,
        ));
        len = len.wrapping_add(input_key_split2(
            x.wrapping_add(MOUSE_PARAM_POS_OFF as u_int),
            (&raw mut buf as *mut ::core::ffi::c_char).offset(len as isize) as *mut u_char,
        ));
        len = len.wrapping_add(input_key_split2(
            y.wrapping_add(MOUSE_PARAM_POS_OFF as u_int),
            (&raw mut buf as *mut ::core::ffi::c_char).offset(len as isize) as *mut u_char,
        ));
    } else {
        if (*m).b.wrapping_add(MOUSE_PARAM_BTN_OFF as u_int) > MOUSE_PARAM_MAX as u_int {
            return 0 as ::core::ffi::c_int;
        }
        len = xsnprintf(
            &raw mut buf as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 40]>(),
            b"\x1B[M\0".as_ptr() as *const ::core::ffi::c_char,
        ) as size_t;
        let c2rust_fresh0 = len;
        len = len.wrapping_add(1);
        buf[c2rust_fresh0] =
            (*m).b.wrapping_add(MOUSE_PARAM_BTN_OFF as u_int) as ::core::ffi::c_char;
        if x.wrapping_add(MOUSE_PARAM_POS_OFF as u_int) > MOUSE_PARAM_MAX as u_int {
            let c2rust_fresh1 = len;
            len = len.wrapping_add(1);
            buf[c2rust_fresh1] = MOUSE_PARAM_MAX as ::core::ffi::c_char;
        } else {
            let c2rust_fresh2 = len;
            len = len.wrapping_add(1);
            buf[c2rust_fresh2] =
                x.wrapping_add(MOUSE_PARAM_POS_OFF as u_int) as ::core::ffi::c_char;
        }
        if y.wrapping_add(MOUSE_PARAM_POS_OFF as u_int) > MOUSE_PARAM_MAX as u_int {
            let c2rust_fresh3 = len;
            len = len.wrapping_add(1);
            buf[c2rust_fresh3] = MOUSE_PARAM_MAX as ::core::ffi::c_char;
        } else {
            let c2rust_fresh4 = len;
            len = len.wrapping_add(1);
            buf[c2rust_fresh4] =
                y.wrapping_add(MOUSE_PARAM_POS_OFF as u_int) as ::core::ffi::c_char;
        }
    }
    *rbuf = &raw mut buf as *mut ::core::ffi::c_char;
    *rlen = len;
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn input_key_mouse(mut wp: *mut window_pane, mut m: *mut mouse_event) {
    let mut s: *mut screen = (*wp).screen;
    let mut x: u_int = 0;
    let mut y: u_int = 0;
    let mut buf: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut len: size_t = 0;
    if (*m).ignore != 0 || (*s).mode & ALL_MOUSE_MODES == 0 as ::core::ffi::c_int {
        return;
    }
    if cmd_mouse_at(wp, m, &raw mut x, &raw mut y, 0 as ::core::ffi::c_int)
        != 0 as ::core::ffi::c_int
    {
        return;
    }
    if window_pane_is_visible(wp) == 0 {
        return;
    }
    if input_key_get_mouse(s, m, x, y, &raw mut buf, &raw mut len) == 0 {
        return;
    }
    log_debug(
        b"writing mouse %.*s to %%%u\0".as_ptr() as *const ::core::ffi::c_char,
        len as ::core::ffi::c_int,
        buf,
        (*wp).id.get(),
    );
    let mut output = InputKeyOutput::Pane(wp);
    input_key_write(
        b"input_key_mouse\0".as_ptr() as *const ::core::ffi::c_char,
        &mut output,
        buf,
        len,
    );
}
