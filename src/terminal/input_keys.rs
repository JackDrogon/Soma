use crate::platform::libc_bindings::{strchr, strcspn, strlen};
use crate::terminal::grid::utf8_char;
use crate::terminal::tty_keys::MouseEvent;
use crate::terminal::utf8::{Utf8Char, utf8_state, utf8_to_data, utf8_towc};
use std::collections::BTreeMap;

pub use crate::config::key_string::Key;
use crate::config::key_string::{KeyModifiers, c0_control, key_to_cstring};
pub use crate::mux::window::window_pane;
pub use crate::terminal::screen::screen;

use crate::command::cmd::cmd_mouse_at;
use crate::mux::window::{window_pane_is_visible, window_pane_write_raw};

use crate::app::log::{log_debug, log_get_level};
use crate::app::tmux::global_options;
use crate::config::options::options_get_number;
pub use crate::platform::libc_bindings::{size_t, u_char, u_int, wchar_t};
use crate::platform::xmalloc::{xcalloc, xsnprintf, xstrdup};
#[derive(Copy, Clone)]
#[repr(C)]
pub struct input_key_entry {
    pub key: Key,
    pub data: *const ::core::ffi::c_char,
}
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
static mut INPUT_KEY_TREE: BTreeMap<Key, *mut input_key_entry> = BTreeMap::new();
static mut input_key_defaults: [input_key_entry; 85] = [
    input_key_entry {
        key: Key::PASTE_START,
        data: b"\x1B[200~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::PASTE_START.with_modifiers(KeyModifiers::IMPLIED_META),
        data: b"\x1B[200~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::PASTE_END,
        data: b"\x1B[201~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::PASTE_END.with_modifiers(KeyModifiers::IMPLIED_META),
        data: b"\x1B[201~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::F1,
        data: b"\x1BOP\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::F2,
        data: b"\x1BOQ\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::F3,
        data: b"\x1BOR\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::F4,
        data: b"\x1BOS\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::F5,
        data: b"\x1B[15~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::F6,
        data: b"\x1B[17~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::F7,
        data: b"\x1B[18~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::F8,
        data: b"\x1B[19~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::F9,
        data: b"\x1B[20~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::F10,
        data: b"\x1B[21~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::F11,
        data: b"\x1B[23~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::F12,
        data: b"\x1B[24~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::IC,
        data: b"\x1B[2~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::DC,
        data: b"\x1B[3~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::HOME,
        data: b"\x1B[1~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::END,
        data: b"\x1B[4~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::NPAGE,
        data: b"\x1B[6~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::PPAGE,
        data: b"\x1B[5~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::BTAB,
        data: b"\x1B[Z\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::UP.with_modifiers(KeyModifiers::CURSOR),
        data: b"\x1BOA\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::DOWN.with_modifiers(KeyModifiers::CURSOR),
        data: b"\x1BOB\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::RIGHT.with_modifiers(KeyModifiers::CURSOR),
        data: b"\x1BOC\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::LEFT.with_modifiers(KeyModifiers::CURSOR),
        data: b"\x1BOD\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::UP,
        data: b"\x1B[A\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::DOWN,
        data: b"\x1B[B\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::RIGHT,
        data: b"\x1B[C\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::LEFT,
        data: b"\x1B[D\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::KP_SLASH.with_modifiers(KeyModifiers::KEYPAD),
        data: b"\x1BOo\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::KP_STAR.with_modifiers(KeyModifiers::KEYPAD),
        data: b"\x1BOj\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::KP_MINUS.with_modifiers(KeyModifiers::KEYPAD),
        data: b"\x1BOm\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::KP_SEVEN.with_modifiers(KeyModifiers::KEYPAD),
        data: b"\x1BOw\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::KP_EIGHT.with_modifiers(KeyModifiers::KEYPAD),
        data: b"\x1BOx\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::KP_NINE.with_modifiers(KeyModifiers::KEYPAD),
        data: b"\x1BOy\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::KP_PLUS.with_modifiers(KeyModifiers::KEYPAD),
        data: b"\x1BOk\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::KP_FOUR.with_modifiers(KeyModifiers::KEYPAD),
        data: b"\x1BOt\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::KP_FIVE.with_modifiers(KeyModifiers::KEYPAD),
        data: b"\x1BOu\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::KP_SIX.with_modifiers(KeyModifiers::KEYPAD),
        data: b"\x1BOv\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::KP_ONE.with_modifiers(KeyModifiers::KEYPAD),
        data: b"\x1BOq\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::KP_TWO.with_modifiers(KeyModifiers::KEYPAD),
        data: b"\x1BOr\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::KP_THREE.with_modifiers(KeyModifiers::KEYPAD),
        data: b"\x1BOs\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::KP_ENTER.with_modifiers(KeyModifiers::KEYPAD),
        data: b"\x1BOM\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::KP_ZERO.with_modifiers(KeyModifiers::KEYPAD),
        data: b"\x1BOp\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::KP_PERIOD.with_modifiers(KeyModifiers::KEYPAD),
        data: b"\x1BOn\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::KP_SLASH,
        data: b"/\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::KP_STAR,
        data: b"*\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::KP_MINUS,
        data: b"-\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::KP_SEVEN,
        data: b"7\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::KP_EIGHT,
        data: b"8\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::KP_NINE,
        data: b"9\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::KP_PLUS,
        data: b"+\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::KP_FOUR,
        data: b"4\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::KP_FIVE,
        data: b"5\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::KP_SIX,
        data: b"6\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::KP_ONE,
        data: b"1\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::KP_TWO,
        data: b"2\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::KP_THREE,
        data: b"3\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::KP_ENTER,
        data: b"\n\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::KP_ZERO,
        data: b"0\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::KP_PERIOD,
        data: b".\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::F1.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        data: b"\x1B[1;_P\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::F2.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        data: b"\x1B[1;_Q\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::F3.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        data: b"\x1B[1;_R\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::F4.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        data: b"\x1B[1;_S\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::F5.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        data: b"\x1B[15;_~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::F6.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        data: b"\x1B[17;_~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::F7.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        data: b"\x1B[18;_~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::F8.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        data: b"\x1B[19;_~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::F9.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        data: b"\x1B[20;_~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::F10.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        data: b"\x1B[21;_~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::F11.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        data: b"\x1B[23;_~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::F12.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        data: b"\x1B[24;_~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::UP.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        data: b"\x1B[1;_A\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::DOWN.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        data: b"\x1B[1;_B\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::RIGHT.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        data: b"\x1B[1;_C\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::LEFT.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        data: b"\x1B[1;_D\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::HOME.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        data: b"\x1B[1;_H\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::END.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        data: b"\x1B[1;_F\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::PPAGE.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        data: b"\x1B[5;_~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::NPAGE.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        data: b"\x1B[6;_~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::IC.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        data: b"\x1B[2;_~\0".as_ptr() as *const ::core::ffi::c_char,
    },
    input_key_entry {
        key: Key::DC.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        data: b"\x1B[3;_~\0".as_ptr() as *const ::core::ffi::c_char,
    },
];
static mut input_key_modifiers: [KeyModifiers; 9] = [
    KeyModifiers::empty(),
    KeyModifiers::empty(),
    KeyModifiers::SHIFT,
    KeyModifiers::META.union(KeyModifiers::IMPLIED_META),
    KeyModifiers::SHIFT
        .union(KeyModifiers::META)
        .union(KeyModifiers::IMPLIED_META),
    KeyModifiers::CTRL,
    KeyModifiers::SHIFT.union(KeyModifiers::CTRL),
    KeyModifiers::META
        .union(KeyModifiers::IMPLIED_META)
        .union(KeyModifiers::CTRL),
    KeyModifiers::SHIFT
        .union(KeyModifiers::META)
        .union(KeyModifiers::IMPLIED_META)
        .union(KeyModifiers::CTRL),
];
unsafe extern "C" fn input_key_get(mut key: Key) -> *mut input_key_entry {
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
    let mut key = Key::default();
    i = 0 as u_int;
    while (i as usize)
        < ::core::mem::size_of::<[input_key_entry; 85]>()
            .wrapping_div(::core::mem::size_of::<input_key_entry>())
    {
        ike = (&raw mut input_key_defaults as *mut input_key_entry).offset(i as isize);
        if !(*ike).key.has(KeyModifiers::BUILD_MODIFIERS) {
            let _ = (*(&raw mut INPUT_KEY_TREE)).insert((*ike).key, ike);
        } else {
            j = 2 as u_int;
            while (j as usize)
                < ::core::mem::size_of::<[KeyModifiers; 9]>()
                    .wrapping_div(::core::mem::size_of::<KeyModifiers>())
            {
                key = (*ike).key.without_modifiers(KeyModifiers::BUILD_MODIFIERS);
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
            u64::from((*ike).key),
            key_to_cstring((*ike).key, true).as_ptr(),
            (*ike).data,
        );
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn input_key_pane(
    mut wp: *mut window_pane,
    mut key: Key,
    mut m: *mut MouseEvent,
) -> ::core::ffi::c_int {
    if log_get_level() != 0 as ::core::ffi::c_int {
        log_debug(
            b"writing key 0x%llx (%s) to %%%u\0".as_ptr() as *const ::core::ffi::c_char,
            u64::from(key),
            key_to_cstring(key, true).as_ptr(),
            (*wp).id.get(),
        );
    }
    if key.is_mouse() {
        if !m.is_null()
            && (*m).pane_id != -1 as ::core::ffi::c_int
            && (*m).pane_id as u_int == (*wp).id.get()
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
unsafe fn input_key_extended(output: &mut InputKeyOutput<'_>, mut key: Key) -> ::core::ffi::c_int {
    const SHIFT_META: KeyModifiers = KeyModifiers::SHIFT.union(KeyModifiers::META);
    const SHIFT_CTRL: KeyModifiers = KeyModifiers::SHIFT.union(KeyModifiers::CTRL);
    const META_CTRL: KeyModifiers = KeyModifiers::META.union(KeyModifiers::CTRL);
    const SHIFT_META_CTRL: KeyModifiers = SHIFT_META.union(KeyModifiers::CTRL);
    let mut tmp: [::core::ffi::c_char; 64] = [0; 64];
    let mut modifier: ::core::ffi::c_char = 0;
    let mut ud: Utf8Char = Utf8Char::EMPTY;
    let mut wc: wchar_t = 0;
    match key.modifiers() {
        KeyModifiers::SHIFT => {
            modifier = '2' as ::core::ffi::c_char;
        }
        KeyModifiers::META => {
            modifier = '3' as ::core::ffi::c_char;
        }
        SHIFT_META => {
            modifier = '4' as ::core::ffi::c_char;
        }
        KeyModifiers::CTRL => {
            modifier = '5' as ::core::ffi::c_char;
        }
        SHIFT_CTRL => {
            modifier = '6' as ::core::ffi::c_char;
        }
        META_CTRL => {
            modifier = '7' as ::core::ffi::c_char;
        }
        SHIFT_META_CTRL => {
            modifier = '8' as ::core::ffi::c_char;
        }
        _ => return -1 as ::core::ffi::c_int,
    }
    if key.is_unicode() {
        utf8_to_data(u64::from(key.base()) as utf8_char, &raw mut ud);
        if utf8_towc(&raw mut ud, &raw mut wc).0 == utf8_state::UTF8_DONE.0 {
            key = Key::from(wc as u64);
        } else {
            return -1 as ::core::ffi::c_int;
        }
    } else {
        key = key.base();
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
            u64::from(key),
        );
    } else {
        xsnprintf(
            &raw mut tmp as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
            b"\x1B[%llu;%cu\0".as_ptr() as *const ::core::ffi::c_char,
            u64::from(key),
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
unsafe fn input_key_vt10x(output: &mut InputKeyOutput<'_>, mut key: Key) -> ::core::ffi::c_int {
    let mut ud: Utf8Char = Utf8Char::EMPTY;
    let mut onlykey: u64 = 0;
    let mut p: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    static mut standard_map: [*const ::core::ffi::c_char; 2] = [
        b"1!9(0)=+;:'\",<.>/-8? 2\0".as_ptr() as *const ::core::ffi::c_char,
        b"119900=+;;'',,..\x1F\x1F\x7F\x7F\0\0\0".as_ptr() as *const ::core::ffi::c_char,
    ];
    log_debug(
        b"%s: key in %llx\0".as_ptr() as *const ::core::ffi::c_char,
        b"input_key_vt10x\0".as_ptr() as *const ::core::ffi::c_char,
        u64::from(key),
    );
    if key.has(KeyModifiers::META) {
        input_key_write(
            b"input_key_vt10x\0".as_ptr() as *const ::core::ffi::c_char,
            output,
            b"\x1B\0".as_ptr() as *const ::core::ffi::c_char,
            1 as size_t,
        );
    }
    if key.is_unicode() {
        utf8_to_data(u64::from(key) as utf8_char, &raw mut ud);
        input_key_write(
            b"input_key_vt10x\0".as_ptr() as *const ::core::ffi::c_char,
            output,
            ud.as_ptr() as *const ::core::ffi::c_char,
            ud.len() as size_t,
        );
        return 0 as ::core::ffi::c_int;
    }
    onlykey = u64::from(key.base());
    if onlykey == '\r' as u64 || onlykey == '\n' as u64 || onlykey == '\t' as u64 {
        key = key.without_modifiers(KeyModifiers::CTRL);
    }
    if key.has(KeyModifiers::CTRL) {
        p = strchr(standard_map[0usize], onlykey as ::core::ffi::c_int)
            as *const ::core::ffi::c_char;
        if !p.is_null() {
            key = Key::from(
                *standard_map[1usize].offset(p.offset_from(standard_map[0usize]) as isize) as u64,
            );
        } else if onlykey >= '3' as u64 && onlykey <= '7' as u64 {
            key = Key::from(onlykey.wrapping_sub('\u{18}' as u64));
        } else if onlykey >= '@' as u64 && onlykey <= '~' as u64 {
            key = Key::from(onlykey & 0x1f);
        } else {
            return -1 as ::core::ffi::c_int;
        }
    }
    log_debug(
        b"%s: key out %llx\0".as_ptr() as *const ::core::ffi::c_char,
        b"input_key_vt10x\0".as_ptr() as *const ::core::ffi::c_char,
        u64::from(key),
    );
    ud = Utf8Char::from_byte((u64::from(key) & 0x7f) as u_char);
    input_key_write(
        b"input_key_vt10x\0".as_ptr() as *const ::core::ffi::c_char,
        output,
        ud.as_ptr() as *const ::core::ffi::c_char,
        1 as size_t,
    );
    return 0 as ::core::ffi::c_int;
}
unsafe fn input_key_mode1(output: &mut InputKeyOutput<'_>, mut key: Key) -> ::core::ffi::c_int {
    let mut onlykey: u64 = 0;
    log_debug(
        b"%s: key in %llx\0".as_ptr() as *const ::core::ffi::c_char,
        b"input_key_mode1\0".as_ptr() as *const ::core::ffi::c_char,
        u64::from(key),
    );
    if key.has(KeyModifiers::META) && !key.has(KeyModifiers::CTRL) {
        return input_key_vt10x(output, key);
    }
    onlykey = u64::from(key.base());
    if key.has(KeyModifiers::CTRL)
        && (onlykey == ' ' as u64
            || onlykey == '/' as u64
            || onlykey == '@' as u64
            || onlykey == '^' as u64
            || onlykey >= '2' as u64 && onlykey <= '8' as u64
            || onlykey >= '@' as u64 && onlykey <= '~' as u64)
    {
        return input_key_vt10x(output, key);
    }
    return -1 as ::core::ffi::c_int;
}
unsafe fn input_key_to(
    mut s: *mut screen,
    output: &mut InputKeyOutput<'_>,
    mut key: Key,
) -> ::core::ffi::c_int {
    let mut ike: *mut input_key_entry = ::core::ptr::null_mut::<input_key_entry>();
    let mut newkey = Key::default();
    let mut ud: Utf8Char = Utf8Char::EMPTY;
    if key.is_mouse() {
        return 0 as ::core::ffi::c_int;
    }
    if key.has(KeyModifiers::LITERAL) {
        ud = Utf8Char::from_byte(u64::from(key) as u_char);
        input_key_write(
            b"input_key\0".as_ptr() as *const ::core::ffi::c_char,
            output,
            ud.as_ptr() as *const ::core::ffi::c_char,
            1 as size_t,
        );
        return 0 as ::core::ffi::c_int;
    }
    if key.base() == Key::BSPACE {
        newkey = Key::from(options_get_number(
            global_options,
            b"backspace\0".as_ptr() as *const ::core::ffi::c_char,
        ) as u64);
        log_debug(
            b"%s: key 0x%llx is backspace -> 0x%llx\0".as_ptr() as *const ::core::ffi::c_char,
            b"input_key\0".as_ptr() as *const ::core::ffi::c_char,
            u64::from(key),
            u64::from(newkey),
        );
        if key.modifiers().is_empty() {
            ud = Utf8Char::from_byte(255 as u_char);
            if newkey.modifiers().is_empty() {
                ud = Utf8Char::from_byte(u64::from(newkey) as u_char);
            } else if newkey.modifiers() == KeyModifiers::CTRL {
                let character = u64::from(newkey.base());
                if character == '?' as u64 {
                    ud = Utf8Char::from_byte(0x7f as u_char);
                } else if character >= '@' as u64 && character <= '_' as u64 {
                    ud = Utf8Char::from_byte(character.wrapping_sub(0x40) as u_char);
                } else if character >= 'a' as u64 && character <= 'z' as u64 {
                    ud = Utf8Char::from_byte(character.wrapping_sub(0x60) as u_char);
                }
            }
            if ud.first_byte() as ::core::ffi::c_int != 255 as ::core::ffi::c_int {
                input_key_write(
                    b"input_key\0".as_ptr() as *const ::core::ffi::c_char,
                    output,
                    ud.as_ptr() as *const ::core::ffi::c_char,
                    1 as size_t,
                );
            }
            return 0 as ::core::ffi::c_int;
        }
        key = newkey | key.modifiers() | key.flags();
    }
    if key.base() == Key::BTAB {
        if (*s).mode & MODE_KEYS_EXTENDED_2 != 0 {
            key = key.with_base(Key::from_char('\t')) | KeyModifiers::SHIFT;
        } else {
            key = key.without_modifiers(key.modifiers());
        }
    }
    if key.base() == key {
        if key == c0_control::C0_HT.key()
            || key == c0_control::C0_CR.key()
            || key == c0_control::C0_ESC.key()
            || key >= Key::from(0x20) && key <= Key::from(0x7f)
        {
            ud = Utf8Char::from_byte(u64::from(key) as u_char);
            input_key_write(
                b"input_key\0".as_ptr() as *const ::core::ffi::c_char,
                output,
                ud.as_ptr() as *const ::core::ffi::c_char,
                1 as size_t,
            );
            return 0 as ::core::ffi::c_int;
        }
        if key.is_unicode() {
            utf8_to_data(u64::from(key) as utf8_char, &raw mut ud);
            input_key_write(
                b"input_key\0".as_ptr() as *const ::core::ffi::c_char,
                output,
                ud.as_ptr() as *const ::core::ffi::c_char,
                ud.len() as size_t,
            );
            return 0 as ::core::ffi::c_int;
        }
    }
    if !(*s).mode & MODE_KKEYPAD != 0 {
        key = key.without_modifiers(KeyModifiers::KEYPAD);
    }
    if !(*s).mode & MODE_KCURSOR != 0 {
        key = key.without_modifiers(KeyModifiers::CURSOR);
    }
    if ike.is_null() {
        ike = input_key_get(key);
    }
    if ike.is_null() && key.has(KeyModifiers::META) && !key.has(KeyModifiers::IMPLIED_META) {
        ike = input_key_get(key.without_modifiers(KeyModifiers::META));
    }
    if ike.is_null() && key.has(KeyModifiers::CURSOR) {
        ike = input_key_get(key.without_modifiers(KeyModifiers::CURSOR));
    }
    if ike.is_null() && key.has(KeyModifiers::KEYPAD) {
        ike = input_key_get(key.without_modifiers(KeyModifiers::KEYPAD));
    }
    if !ike.is_null() {
        log_debug(
            b"%s: found key 0x%llx: \"%s\"\0".as_ptr() as *const ::core::ffi::c_char,
            b"input_key\0".as_ptr() as *const ::core::ffi::c_char,
            u64::from(key),
            (*ike).data,
        );
        if key.is_paste() && !(*s).mode & MODE_BRACKETPASTE != 0 {
            return 0 as ::core::ffi::c_int;
        }
        if key.has(KeyModifiers::META) && !key.has(KeyModifiers::IMPLIED_META) {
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
    if key.is_user() || key.is_special() || key.is_mouse() {
        log_debug(
            b"%s: ignoring key 0x%llx\0".as_ptr() as *const ::core::ffi::c_char,
            b"input_key\0".as_ptr() as *const ::core::ffi::c_char,
            u64::from(key),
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

pub unsafe fn input_key_bytes(s: *mut screen, key: Key) -> Vec<u8> {
    let mut bytes = Vec::new();
    input_key_to(s, &mut InputKeyOutput::Bytes(&mut bytes), key);
    bytes
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn input_key_get_mouse(
    mut s: *mut screen,
    mut m: *mut MouseEvent,
    mut x: u_int,
    mut y: u_int,
    mut rbuf: *mut *const ::core::ffi::c_char,
    mut rlen: *mut size_t,
) -> ::core::ffi::c_int {
    static mut buf: [::core::ffi::c_char; 40] = [0; 40];
    let mut len: size_t = 0;
    *rbuf = ::core::ptr::null::<::core::ffi::c_char>();
    *rlen = 0 as size_t;
    if (*m).button & MOUSE_MASK_DRAG as u_int != 0
        && (*s).mode & MOTION_MOUSE_MODES == 0 as ::core::ffi::c_int
    {
        return 0 as ::core::ffi::c_int;
    }
    if (*s).mode & ALL_MOUSE_MODES == 0 as ::core::ffi::c_int {
        return 0 as ::core::ffi::c_int;
    }
    if (*m).sgr_type != ' ' as u_int {
        if (*m).sgr_button & MOUSE_MASK_DRAG as u_int != 0
            && (*m).sgr_button & MOUSE_MASK_BUTTONS as u_int == 3 as u_int
            && !(*s).mode & MODE_MOUSE_ALL != 0
        {
            return 0 as ::core::ffi::c_int;
        }
    } else if (*m).button & MOUSE_MASK_DRAG as u_int != 0
        && (*m).button & MOUSE_MASK_BUTTONS as u_int == 3 as u_int
        && (*m).last_button & MOUSE_MASK_BUTTONS as u_int == 3 as u_int
        && !(*s).mode & MODE_MOUSE_ALL != 0
    {
        return 0 as ::core::ffi::c_int;
    }
    if (*m).sgr_type != ' ' as u_int && (*s).mode & MODE_MOUSE_SGR != 0 {
        len = xsnprintf(
            &raw mut buf as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 40]>(),
            b"\x1B[<%u;%u;%u%c\0".as_ptr() as *const ::core::ffi::c_char,
            (*m).sgr_button,
            x.wrapping_add(1 as u_int),
            y.wrapping_add(1 as u_int),
            (*m).sgr_type,
        ) as size_t;
    } else if (*s).mode & MODE_MOUSE_UTF8 != 0 {
        if (*m).button > (MOUSE_PARAM_UTF8_MAX - MOUSE_PARAM_BTN_OFF) as u_int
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
            (*m).button.wrapping_add(MOUSE_PARAM_BTN_OFF as u_int),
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
        if (*m).button.wrapping_add(MOUSE_PARAM_BTN_OFF as u_int) > MOUSE_PARAM_MAX as u_int {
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
            (*m).button.wrapping_add(MOUSE_PARAM_BTN_OFF as u_int) as ::core::ffi::c_char;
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
unsafe extern "C" fn input_key_mouse(mut wp: *mut window_pane, mut m: *mut MouseEvent) {
    let mut s: *mut screen = (*wp).screen;
    let mut x: u_int = 0;
    let mut y: u_int = 0;
    let mut buf: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut len: size_t = 0;
    if (*m).ignore || (*s).mode & ALL_MOUSE_MODES == 0 as ::core::ffi::c_int {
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
