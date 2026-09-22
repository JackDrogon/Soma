pub use crate::terminal::grid::utf8_data;
pub use crate::terminal::tty::tty;
pub use crate::terminal::tty::tty_code_code;
use crate::terminal::tty_term::{tty_term_has, tty_term_number};

use crate::platform::libc_bindings::{bsearch, strcmp};
pub use crate::platform::libc_bindings::{size_t, u_char, u_int, uint64_t};
#[derive(Copy, Clone)]
#[repr(C)]
pub struct tty_acs_entry {
    pub key: u_char,
    pub string: *const ::core::ffi::c_char,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct tty_acs_reverse_entry {
    pub string: *const ::core::ffi::c_char,
    pub key: u_char,
}
pub const CLIENT_UTF8: ::core::ffi::c_int = 0x10000 as ::core::ffi::c_int;
static mut tty_acs_table: [tty_acs_entry; 36] = [
    tty_acs_entry {
        key: '+' as u_char,
        string: b"\xE2\x86\x92\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_acs_entry {
        key: ',' as u_char,
        string: b"\xE2\x86\x90\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_acs_entry {
        key: '-' as u_char,
        string: b"\xE2\x86\x91\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_acs_entry {
        key: '.' as u_char,
        string: b"\xE2\x86\x93\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_acs_entry {
        key: '0' as u_char,
        string: b"\xE2\x96\xAE\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_acs_entry {
        key: '`' as u_char,
        string: b"\xE2\x97\x86\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_acs_entry {
        key: 'a' as u_char,
        string: b"\xE2\x96\x92\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_acs_entry {
        key: 'b' as u_char,
        string: b"\xE2\x90\x89\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_acs_entry {
        key: 'c' as u_char,
        string: b"\xE2\x90\x8C\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_acs_entry {
        key: 'd' as u_char,
        string: b"\xE2\x90\x8D\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_acs_entry {
        key: 'e' as u_char,
        string: b"\xE2\x90\x8A\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_acs_entry {
        key: 'f' as u_char,
        string: b"\xC2\xB0\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_acs_entry {
        key: 'g' as u_char,
        string: b"\xC2\xB1\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_acs_entry {
        key: 'h' as u_char,
        string: b"\xE2\x90\xA4\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_acs_entry {
        key: 'i' as u_char,
        string: b"\xE2\x90\x8B\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_acs_entry {
        key: 'j' as u_char,
        string: b"\xE2\x94\x98\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_acs_entry {
        key: 'k' as u_char,
        string: b"\xE2\x94\x90\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_acs_entry {
        key: 'l' as u_char,
        string: b"\xE2\x94\x8C\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_acs_entry {
        key: 'm' as u_char,
        string: b"\xE2\x94\x94\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_acs_entry {
        key: 'n' as u_char,
        string: b"\xE2\x94\xBC\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_acs_entry {
        key: 'o' as u_char,
        string: b"\xE2\x8E\xBA\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_acs_entry {
        key: 'p' as u_char,
        string: b"\xE2\x8E\xBB\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_acs_entry {
        key: 'q' as u_char,
        string: b"\xE2\x94\x80\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_acs_entry {
        key: 'r' as u_char,
        string: b"\xE2\x8E\xBC\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_acs_entry {
        key: 's' as u_char,
        string: b"\xE2\x8E\xBD\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_acs_entry {
        key: 't' as u_char,
        string: b"\xE2\x94\x9C\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_acs_entry {
        key: 'u' as u_char,
        string: b"\xE2\x94\xA4\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_acs_entry {
        key: 'v' as u_char,
        string: b"\xE2\x94\xB4\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_acs_entry {
        key: 'w' as u_char,
        string: b"\xE2\x94\xAC\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_acs_entry {
        key: 'x' as u_char,
        string: b"\xE2\x94\x82\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_acs_entry {
        key: 'y' as u_char,
        string: b"\xE2\x89\xA4\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_acs_entry {
        key: 'z' as u_char,
        string: b"\xE2\x89\xA5\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_acs_entry {
        key: '{' as u_char,
        string: b"\xCF\x80\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_acs_entry {
        key: '|' as u_char,
        string: b"\xE2\x89\xA0\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_acs_entry {
        key: '}' as u_char,
        string: b"\xC2\xA3\0".as_ptr() as *const ::core::ffi::c_char,
    },
    tty_acs_entry {
        key: '~' as u_char,
        string: b"\xC2\xB7\0".as_ptr() as *const ::core::ffi::c_char,
    },
];
static mut tty_acs_reverse2: [tty_acs_reverse_entry; 1] = [tty_acs_reverse_entry {
    string: b"\xC2\xB7\0".as_ptr() as *const ::core::ffi::c_char,
    key: '~' as u_char,
}];
static mut tty_acs_reverse3: [tty_acs_reverse_entry; 32] = [
    tty_acs_reverse_entry {
        string: b"\xE2\x94\x80\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'q' as u_char,
    },
    tty_acs_reverse_entry {
        string: b"\xE2\x94\x81\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'q' as u_char,
    },
    tty_acs_reverse_entry {
        string: b"\xE2\x94\x82\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'x' as u_char,
    },
    tty_acs_reverse_entry {
        string: b"\xE2\x94\x83\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'x' as u_char,
    },
    tty_acs_reverse_entry {
        string: b"\xE2\x94\x8C\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'l' as u_char,
    },
    tty_acs_reverse_entry {
        string: b"\xE2\x94\x8F\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'k' as u_char,
    },
    tty_acs_reverse_entry {
        string: b"\xE2\x94\x90\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'k' as u_char,
    },
    tty_acs_reverse_entry {
        string: b"\xE2\x94\x93\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'l' as u_char,
    },
    tty_acs_reverse_entry {
        string: b"\xE2\x94\x94\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'm' as u_char,
    },
    tty_acs_reverse_entry {
        string: b"\xE2\x94\x97\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'm' as u_char,
    },
    tty_acs_reverse_entry {
        string: b"\xE2\x94\x98\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'j' as u_char,
    },
    tty_acs_reverse_entry {
        string: b"\xE2\x94\x9B\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'j' as u_char,
    },
    tty_acs_reverse_entry {
        string: b"\xE2\x94\x9C\0".as_ptr() as *const ::core::ffi::c_char,
        key: 't' as u_char,
    },
    tty_acs_reverse_entry {
        string: b"\xE2\x94\xA3\0".as_ptr() as *const ::core::ffi::c_char,
        key: 't' as u_char,
    },
    tty_acs_reverse_entry {
        string: b"\xE2\x94\xA4\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'u' as u_char,
    },
    tty_acs_reverse_entry {
        string: b"\xE2\x94\xAB\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'u' as u_char,
    },
    tty_acs_reverse_entry {
        string: b"\xE2\x94\xB3\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'w' as u_char,
    },
    tty_acs_reverse_entry {
        string: b"\xE2\x94\xB4\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'v' as u_char,
    },
    tty_acs_reverse_entry {
        string: b"\xE2\x94\xBB\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'v' as u_char,
    },
    tty_acs_reverse_entry {
        string: b"\xE2\x94\xBC\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'n' as u_char,
    },
    tty_acs_reverse_entry {
        string: b"\xE2\x95\x8B\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'n' as u_char,
    },
    tty_acs_reverse_entry {
        string: b"\xE2\x95\x90\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'q' as u_char,
    },
    tty_acs_reverse_entry {
        string: b"\xE2\x95\x91\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'x' as u_char,
    },
    tty_acs_reverse_entry {
        string: b"\xE2\x95\x94\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'l' as u_char,
    },
    tty_acs_reverse_entry {
        string: b"\xE2\x95\x97\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'k' as u_char,
    },
    tty_acs_reverse_entry {
        string: b"\xE2\x95\x9A\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'm' as u_char,
    },
    tty_acs_reverse_entry {
        string: b"\xE2\x95\x9D\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'j' as u_char,
    },
    tty_acs_reverse_entry {
        string: b"\xE2\x95\xA0\0".as_ptr() as *const ::core::ffi::c_char,
        key: 't' as u_char,
    },
    tty_acs_reverse_entry {
        string: b"\xE2\x95\xA3\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'u' as u_char,
    },
    tty_acs_reverse_entry {
        string: b"\xE2\x95\xA6\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'w' as u_char,
    },
    tty_acs_reverse_entry {
        string: b"\xE2\x95\xA9\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'v' as u_char,
    },
    tty_acs_reverse_entry {
        string: b"\xE2\x95\xAC\0".as_ptr() as *const ::core::ffi::c_char,
        key: 'n' as u_char,
    },
];
static mut tty_acs_double_borders_list: [utf8_data; 13] = unsafe {
    [
        utf8_data {
            data: ::core::mem::transmute::<[u8; 32], [u_char; 32]>(
                *b"\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            ),
            have: 0 as u_char,
            size: 0 as u_char,
            width: 0 as u_char,
        },
        utf8_data {
            data: ::core::mem::transmute::<[u8; 32], [u_char; 32]>(
                *b"\xE2\x95\x91\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            ),
            have: 0 as u_char,
            size: 3 as u_char,
            width: 1 as u_char,
        },
        utf8_data {
            data: ::core::mem::transmute::<[u8; 32], [u_char; 32]>(
                *b"\xE2\x95\x90\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            ),
            have: 0 as u_char,
            size: 3 as u_char,
            width: 1 as u_char,
        },
        utf8_data {
            data: ::core::mem::transmute::<[u8; 32], [u_char; 32]>(
                *b"\xE2\x95\x94\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            ),
            have: 0 as u_char,
            size: 3 as u_char,
            width: 1 as u_char,
        },
        utf8_data {
            data: ::core::mem::transmute::<[u8; 32], [u_char; 32]>(
                *b"\xE2\x95\x97\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            ),
            have: 0 as u_char,
            size: 3 as u_char,
            width: 1 as u_char,
        },
        utf8_data {
            data: ::core::mem::transmute::<[u8; 32], [u_char; 32]>(
                *b"\xE2\x95\x9A\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            ),
            have: 0 as u_char,
            size: 3 as u_char,
            width: 1 as u_char,
        },
        utf8_data {
            data: ::core::mem::transmute::<[u8; 32], [u_char; 32]>(
                *b"\xE2\x95\x9D\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            ),
            have: 0 as u_char,
            size: 3 as u_char,
            width: 1 as u_char,
        },
        utf8_data {
            data: ::core::mem::transmute::<[u8; 32], [u_char; 32]>(
                *b"\xE2\x95\xA6\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            ),
            have: 0 as u_char,
            size: 3 as u_char,
            width: 1 as u_char,
        },
        utf8_data {
            data: ::core::mem::transmute::<[u8; 32], [u_char; 32]>(
                *b"\xE2\x95\xA9\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            ),
            have: 0 as u_char,
            size: 3 as u_char,
            width: 1 as u_char,
        },
        utf8_data {
            data: ::core::mem::transmute::<[u8; 32], [u_char; 32]>(
                *b"\xE2\x95\xA0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            ),
            have: 0 as u_char,
            size: 3 as u_char,
            width: 1 as u_char,
        },
        utf8_data {
            data: ::core::mem::transmute::<[u8; 32], [u_char; 32]>(
                *b"\xE2\x95\xA3\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            ),
            have: 0 as u_char,
            size: 3 as u_char,
            width: 1 as u_char,
        },
        utf8_data {
            data: ::core::mem::transmute::<[u8; 32], [u_char; 32]>(
                *b"\xE2\x95\xAC\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            ),
            have: 0 as u_char,
            size: 3 as u_char,
            width: 1 as u_char,
        },
        utf8_data {
            data: ::core::mem::transmute::<[u8; 32], [u_char; 32]>(
                *b"\xC2\xB7\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            ),
            have: 0 as u_char,
            size: 2 as u_char,
            width: 1 as u_char,
        },
    ]
};
static mut tty_acs_heavy_borders_list: [utf8_data; 13] = unsafe {
    [
        utf8_data {
            data: ::core::mem::transmute::<[u8; 32], [u_char; 32]>(
                *b"\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            ),
            have: 0 as u_char,
            size: 0 as u_char,
            width: 0 as u_char,
        },
        utf8_data {
            data: ::core::mem::transmute::<[u8; 32], [u_char; 32]>(
                *b"\xE2\x94\x83\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            ),
            have: 0 as u_char,
            size: 3 as u_char,
            width: 1 as u_char,
        },
        utf8_data {
            data: ::core::mem::transmute::<[u8; 32], [u_char; 32]>(
                *b"\xE2\x94\x81\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            ),
            have: 0 as u_char,
            size: 3 as u_char,
            width: 1 as u_char,
        },
        utf8_data {
            data: ::core::mem::transmute::<[u8; 32], [u_char; 32]>(
                *b"\xE2\x94\x8F\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            ),
            have: 0 as u_char,
            size: 3 as u_char,
            width: 1 as u_char,
        },
        utf8_data {
            data: ::core::mem::transmute::<[u8; 32], [u_char; 32]>(
                *b"\xE2\x94\x93\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            ),
            have: 0 as u_char,
            size: 3 as u_char,
            width: 1 as u_char,
        },
        utf8_data {
            data: ::core::mem::transmute::<[u8; 32], [u_char; 32]>(
                *b"\xE2\x94\x97\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            ),
            have: 0 as u_char,
            size: 3 as u_char,
            width: 1 as u_char,
        },
        utf8_data {
            data: ::core::mem::transmute::<[u8; 32], [u_char; 32]>(
                *b"\xE2\x94\x9B\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            ),
            have: 0 as u_char,
            size: 3 as u_char,
            width: 1 as u_char,
        },
        utf8_data {
            data: ::core::mem::transmute::<[u8; 32], [u_char; 32]>(
                *b"\xE2\x94\xB3\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            ),
            have: 0 as u_char,
            size: 3 as u_char,
            width: 1 as u_char,
        },
        utf8_data {
            data: ::core::mem::transmute::<[u8; 32], [u_char; 32]>(
                *b"\xE2\x94\xBB\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            ),
            have: 0 as u_char,
            size: 3 as u_char,
            width: 1 as u_char,
        },
        utf8_data {
            data: ::core::mem::transmute::<[u8; 32], [u_char; 32]>(
                *b"\xE2\x94\xA3\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            ),
            have: 0 as u_char,
            size: 3 as u_char,
            width: 1 as u_char,
        },
        utf8_data {
            data: ::core::mem::transmute::<[u8; 32], [u_char; 32]>(
                *b"\xE2\x94\xAB\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            ),
            have: 0 as u_char,
            size: 3 as u_char,
            width: 1 as u_char,
        },
        utf8_data {
            data: ::core::mem::transmute::<[u8; 32], [u_char; 32]>(
                *b"\xE2\x95\x8B\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            ),
            have: 0 as u_char,
            size: 3 as u_char,
            width: 1 as u_char,
        },
        utf8_data {
            data: ::core::mem::transmute::<[u8; 32], [u_char; 32]>(
                *b"\xC2\xB7\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            ),
            have: 0 as u_char,
            size: 2 as u_char,
            width: 1 as u_char,
        },
    ]
};
static mut tty_acs_rounded_borders_list: [utf8_data; 13] = unsafe {
    [
        utf8_data {
            data: ::core::mem::transmute::<[u8; 32], [u_char; 32]>(
                *b"\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            ),
            have: 0 as u_char,
            size: 0 as u_char,
            width: 0 as u_char,
        },
        utf8_data {
            data: ::core::mem::transmute::<[u8; 32], [u_char; 32]>(
                *b"\xE2\x94\x82\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            ),
            have: 0 as u_char,
            size: 3 as u_char,
            width: 1 as u_char,
        },
        utf8_data {
            data: ::core::mem::transmute::<[u8; 32], [u_char; 32]>(
                *b"\xE2\x94\x80\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            ),
            have: 0 as u_char,
            size: 3 as u_char,
            width: 1 as u_char,
        },
        utf8_data {
            data: ::core::mem::transmute::<[u8; 32], [u_char; 32]>(
                *b"\xE2\x95\xAD\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            ),
            have: 0 as u_char,
            size: 3 as u_char,
            width: 1 as u_char,
        },
        utf8_data {
            data: ::core::mem::transmute::<[u8; 32], [u_char; 32]>(
                *b"\xE2\x95\xAE\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            ),
            have: 0 as u_char,
            size: 3 as u_char,
            width: 1 as u_char,
        },
        utf8_data {
            data: ::core::mem::transmute::<[u8; 32], [u_char; 32]>(
                *b"\xE2\x95\xB0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            ),
            have: 0 as u_char,
            size: 3 as u_char,
            width: 1 as u_char,
        },
        utf8_data {
            data: ::core::mem::transmute::<[u8; 32], [u_char; 32]>(
                *b"\xE2\x95\xAF\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            ),
            have: 0 as u_char,
            size: 3 as u_char,
            width: 1 as u_char,
        },
        utf8_data {
            data: ::core::mem::transmute::<[u8; 32], [u_char; 32]>(
                *b"\xE2\x94\xB3\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            ),
            have: 0 as u_char,
            size: 3 as u_char,
            width: 1 as u_char,
        },
        utf8_data {
            data: ::core::mem::transmute::<[u8; 32], [u_char; 32]>(
                *b"\xE2\x94\xBB\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            ),
            have: 0 as u_char,
            size: 3 as u_char,
            width: 1 as u_char,
        },
        utf8_data {
            data: ::core::mem::transmute::<[u8; 32], [u_char; 32]>(
                *b"\xE2\x94\x9C\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            ),
            have: 0 as u_char,
            size: 3 as u_char,
            width: 1 as u_char,
        },
        utf8_data {
            data: ::core::mem::transmute::<[u8; 32], [u_char; 32]>(
                *b"\xE2\x94\xA4\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            ),
            have: 0 as u_char,
            size: 3 as u_char,
            width: 1 as u_char,
        },
        utf8_data {
            data: ::core::mem::transmute::<[u8; 32], [u_char; 32]>(
                *b"\xE2\x95\x8B\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            ),
            have: 0 as u_char,
            size: 3 as u_char,
            width: 1 as u_char,
        },
        utf8_data {
            data: ::core::mem::transmute::<[u8; 32], [u_char; 32]>(
                *b"\xC2\xB7\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            ),
            have: 0 as u_char,
            size: 2 as u_char,
            width: 1 as u_char,
        },
    ]
};
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_acs_double_borders(
    mut cell_type: ::core::ffi::c_int,
) -> *const utf8_data {
    return (&raw const tty_acs_double_borders_list as *const utf8_data).offset(cell_type as isize);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_acs_heavy_borders(
    mut cell_type: ::core::ffi::c_int,
) -> *const utf8_data {
    return (&raw const tty_acs_heavy_borders_list as *const utf8_data).offset(cell_type as isize);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_acs_rounded_borders(
    mut cell_type: ::core::ffi::c_int,
) -> *const utf8_data {
    return (&raw const tty_acs_rounded_borders_list as *const utf8_data)
        .offset(cell_type as isize);
}
unsafe extern "C" fn tty_acs_cmp(
    mut key: *const ::core::ffi::c_void,
    mut value: *const ::core::ffi::c_void,
) -> ::core::ffi::c_int {
    let mut entry: *const tty_acs_entry = value as *const tty_acs_entry;
    let mut test: ::core::ffi::c_int = *(key as *mut u_char) as ::core::ffi::c_int;
    return test - (*entry).key as ::core::ffi::c_int;
}
unsafe extern "C" fn tty_acs_reverse_cmp(
    mut key: *const ::core::ffi::c_void,
    mut value: *const ::core::ffi::c_void,
) -> ::core::ffi::c_int {
    let mut entry: *const tty_acs_reverse_entry = value as *const tty_acs_reverse_entry;
    let mut test: *const ::core::ffi::c_char = key as *const ::core::ffi::c_char;
    return strcmp(test, (*entry).string);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_acs_needed(mut tty: *mut tty) -> ::core::ffi::c_int {
    if tty.is_null() {
        return 0 as ::core::ffi::c_int;
    }
    if tty_term_has((*tty).term, tty_code_code::TTYC_U8) != 0
        && tty_term_number((*tty).term, tty_code_code::TTYC_U8) == 0 as ::core::ffi::c_int
    {
        return 1 as ::core::ffi::c_int;
    }
    if (*(*tty).client).flags & CLIENT_UTF8 as uint64_t != 0 {
        return 0 as ::core::ffi::c_int;
    }
    return 1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_acs_get(
    mut tty: *mut tty,
    mut ch: u_char,
) -> *const ::core::ffi::c_char {
    let mut entry: *const tty_acs_entry = ::core::ptr::null::<tty_acs_entry>();
    if tty_acs_needed(tty) != 0 {
        if (*(*tty).term).acs[ch as usize][0usize] as ::core::ffi::c_int
            == '\0' as ::core::ffi::c_int
        {
            return ::core::ptr::null::<::core::ffi::c_char>();
        }
        return (&raw mut *(&raw mut (*(*tty).term).acs as *mut [::core::ffi::c_char; 2])
            .offset(ch as isize) as *mut ::core::ffi::c_char)
            .offset(0isize);
    }
    entry = bsearch(
        &raw mut ch as *const ::core::ffi::c_void,
        &raw const tty_acs_table as *const tty_acs_entry as *const ::core::ffi::c_void,
        ::core::mem::size_of::<[tty_acs_entry; 36]>()
            .wrapping_div(::core::mem::size_of::<tty_acs_entry>()),
        ::core::mem::size_of::<tty_acs_entry>(),
        Some(
            tty_acs_cmp
                as unsafe extern "C" fn(
                    *const ::core::ffi::c_void,
                    *const ::core::ffi::c_void,
                ) -> ::core::ffi::c_int,
        ),
    ) as *const ::core::ffi::c_void as *const tty_acs_entry;
    if entry.is_null() {
        return ::core::ptr::null::<::core::ffi::c_char>();
    }
    return (*entry).string;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_acs_reverse_get(
    _tty: *mut tty,
    mut s: *const ::core::ffi::c_char,
    mut slen: size_t,
) -> ::core::ffi::c_int {
    let mut table: *const tty_acs_reverse_entry = ::core::ptr::null::<tty_acs_reverse_entry>();
    let mut entry: *const tty_acs_reverse_entry = ::core::ptr::null::<tty_acs_reverse_entry>();
    let mut items: u_int = 0;
    if slen == 2 as size_t {
        table = &raw const tty_acs_reverse2 as *const tty_acs_reverse_entry;
        items = ::core::mem::size_of::<[tty_acs_reverse_entry; 1]>()
            .wrapping_div(::core::mem::size_of::<tty_acs_reverse_entry>()) as u_int;
    } else if slen == 3 as size_t {
        table = &raw const tty_acs_reverse3 as *const tty_acs_reverse_entry;
        items = ::core::mem::size_of::<[tty_acs_reverse_entry; 32]>()
            .wrapping_div(::core::mem::size_of::<tty_acs_reverse_entry>()) as u_int;
    } else {
        return -1 as ::core::ffi::c_int;
    }
    entry = bsearch(
        s as *const ::core::ffi::c_void,
        table as *const ::core::ffi::c_void,
        items as size_t,
        ::core::mem::size_of::<tty_acs_reverse_entry>(),
        Some(
            tty_acs_reverse_cmp
                as unsafe extern "C" fn(
                    *const ::core::ffi::c_void,
                    *const ::core::ffi::c_void,
                ) -> ::core::ffi::c_int,
        ),
    ) as *const ::core::ffi::c_void as *const tty_acs_reverse_entry;
    if entry.is_null() {
        return -1 as ::core::ffi::c_int;
    }
    return (*entry).key as ::core::ffi::c_int;
}
