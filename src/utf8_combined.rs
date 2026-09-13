unsafe extern "C" {
    unsafe fn memcmp(
        __s1: *const ::core::ffi::c_void,
        __s2: *const ::core::ffi::c_void,
        __n: size_t,
    ) -> ::core::ffi::c_int;
    unsafe fn utf8_towc(_: *const utf8_data, _: *mut wchar_t) -> utf8_state;
}
pub type __u_char = ::core::ffi::c_uchar;
pub type __u_int = ::core::ffi::c_uint;
pub type u_char = __u_char;
pub type u_int = __u_int;
pub type size_t = usize;
pub type wchar_t = ::libc::wchar_t;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct utf8_data {
    pub data: [u_char; 32],
    pub have: u_char,
    pub size: u_char,
    pub width: u_char,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct utf8_state(pub ::core::ffi::c_uint);
impl utf8_state {
    pub const UTF8_MORE: Self = Self(0);
    pub const UTF8_DONE: Self = Self(1);
    pub const UTF8_ERROR: Self = Self(2);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct hanguljamo_state(pub ::core::ffi::c_uint);
impl hanguljamo_state {
    pub const HANGULJAMO_STATE_NOT_HANGULJAMO: Self = Self(0);
    pub const HANGULJAMO_STATE_CHOSEONG: Self = Self(1);
    pub const HANGULJAMO_STATE_COMPOSABLE: Self = Self(2);
    pub const HANGULJAMO_STATE_NOT_COMPOSABLE: Self = Self(3);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct hanguljamo_class(pub ::core::ffi::c_uint);
impl hanguljamo_class {
    pub const HANGULJAMO_CLASS_NOT_HANGULJAMO: Self = Self(0);
    pub const HANGULJAMO_CLASS_CHOSEONG: Self = Self(1);
    pub const HANGULJAMO_CLASS_JUNGSEONG: Self = Self(2);
    pub const HANGULJAMO_CLASS_JONGSEONG: Self = Self(3);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct hanguljamo_subclass(pub ::core::ffi::c_uint);
impl hanguljamo_subclass {
    pub const HANGULJAMO_SUBCLASS_NOT_HANGULJAMO: Self = Self(0);
    pub const HANGULJAMO_SUBCLASS_CHOSEONG: Self = Self(1);
    pub const HANGULJAMO_SUBCLASS_OLD_CHOSEONG: Self = Self(2);
    pub const HANGULJAMO_SUBCLASS_CHOSEONG_FILLER: Self = Self(3);
    pub const HANGULJAMO_SUBCLASS_JUNGSEONG_FILLER: Self = Self(4);
    pub const HANGULJAMO_SUBCLASS_JUNGSEONG: Self = Self(5);
    pub const HANGULJAMO_SUBCLASS_OLD_JUNGSEONG: Self = Self(6);
    pub const HANGULJAMO_SUBCLASS_JONGSEONG: Self = Self(7);
    pub const HANGULJAMO_SUBCLASS_OLD_JONGSEONG: Self = Self(8);
    pub const HANGULJAMO_SUBCLASS_EXTENDED_OLD_CHOSEONG: Self = Self(9);
    pub const HANGULJAMO_SUBCLASS_EXTENDED_OLD_JUNGSEONG: Self = Self(10);
    pub const HANGULJAMO_SUBCLASS_EXTENDED_OLD_JONGSEONG: Self = Self(11);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn utf8_has_zwj(mut ud: *const utf8_data) -> ::core::ffi::c_int {
    if ((*ud).size as ::core::ffi::c_int) < 3 as ::core::ffi::c_int {
        return 0 as ::core::ffi::c_int;
    }
    return (memcmp(
        (&raw const (*ud).data as *const u_char)
            .offset((*ud).size as ::core::ffi::c_int as isize)
            .offset(-(3 as ::core::ffi::c_int as isize)) as *const ::core::ffi::c_void,
        b"\xE2\x80\x8D\0".as_ptr() as *const ::core::ffi::c_char
            as *const ::core::ffi::c_void,
        3 as size_t,
    ) == 0 as ::core::ffi::c_int) as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn utf8_is_zwj(mut ud: *const utf8_data) -> ::core::ffi::c_int {
    if (*ud).size as ::core::ffi::c_int != 3 as ::core::ffi::c_int {
        return 0 as ::core::ffi::c_int;
    }
    return (memcmp(
        &raw const (*ud).data as *const u_char as *const ::core::ffi::c_void,
        b"\xE2\x80\x8D\0".as_ptr() as *const ::core::ffi::c_char
            as *const ::core::ffi::c_void,
        3 as size_t,
    ) == 0 as ::core::ffi::c_int) as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn utf8_is_vs(mut ud: *const utf8_data) -> ::core::ffi::c_int {
    if (*ud).size as ::core::ffi::c_int != 3 as ::core::ffi::c_int {
        return 0 as ::core::ffi::c_int;
    }
    return (memcmp(
        &raw const (*ud).data as *const u_char as *const ::core::ffi::c_void,
        b"\xEF\xB8\x8F\0".as_ptr() as *const ::core::ffi::c_char
            as *const ::core::ffi::c_void,
        3 as size_t,
    ) == 0 as ::core::ffi::c_int) as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn utf8_is_hangul_filler(
    mut ud: *const utf8_data,
) -> ::core::ffi::c_int {
    if (*ud).size as ::core::ffi::c_int != 3 as ::core::ffi::c_int {
        return 0 as ::core::ffi::c_int;
    }
    return (memcmp(
        &raw const (*ud).data as *const u_char as *const ::core::ffi::c_void,
        b"\xE3\x85\xA4\0".as_ptr() as *const ::core::ffi::c_char
            as *const ::core::ffi::c_void,
        3 as size_t,
    ) == 0 as ::core::ffi::c_int) as ::core::ffi::c_int;
}
unsafe extern "C" fn utf8_regional_count(mut ud: *const utf8_data) -> u_int {
    let mut count: u_int = 0 as u_int;
    let mut i: u_int = 0;
    i = 0 as u_int;
    while i.wrapping_add(4 as u_int) <= (*ud).size as u_int {
        if (*ud).data[i as usize] as ::core::ffi::c_int == 0xf0 as ::core::ffi::c_int
            && (*ud).data[i.wrapping_add(1 as u_int) as usize] as ::core::ffi::c_int
                == 0x9f as ::core::ffi::c_int
            && (*ud).data[i.wrapping_add(2 as u_int) as usize] as ::core::ffi::c_int
                == 0x87 as ::core::ffi::c_int
            && (*ud).data[i.wrapping_add(3 as u_int) as usize] as ::core::ffi::c_int
                >= 0xa6 as ::core::ffi::c_int
            && (*ud).data[i.wrapping_add(3 as u_int) as usize] as ::core::ffi::c_int
                <= 0xbf as ::core::ffi::c_int
        {
            count = count.wrapping_add(1);
        }
        i = i.wrapping_add(1);
    }
    return count;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn utf8_should_combine(
    mut with: *const utf8_data,
    mut add: *const utf8_data,
) -> ::core::ffi::c_int {
    let mut w: wchar_t = 0;
    let mut a: wchar_t = 0;
    if utf8_towc(with, &raw mut w).0 != utf8_state::UTF8_DONE.0 {
        return 0 as ::core::ffi::c_int;
    }
    if utf8_towc(add, &raw mut a).0 != utf8_state::UTF8_DONE.0 {
        return 0 as ::core::ffi::c_int;
    }
    if a >= 0x1f1e6 as wchar_t && a <= 0x1f1ff as wchar_t
        && (w >= 0x1f1e6 as wchar_t && w <= 0x1f1ff as wchar_t)
    {
        if utf8_regional_count(with) != 1 as u_int {
            return 0 as ::core::ffi::c_int;
        }
        if utf8_regional_count(add) != 1 as u_int {
            return 0 as ::core::ffi::c_int;
        }
        return 1 as ::core::ffi::c_int;
    }
    match a {
        0x1f44b | 0x1f44c | 0x1f44d | 0x1f44e | 0x1f44f | 0x1f450 | 0x1f466 | 0x1f467
        | 0x1f468 | 0x1f469 | 0x1f46e | 0x1f470 | 0x1f471 | 0x1f472 | 0x1f473 | 0x1f474
        | 0x1f475 | 0x1f476 | 0x1f477 | 0x1f478 | 0x1f47c | 0x1f481 | 0x1f482 | 0x1f483
        | 0x1f485 | 0x1f486 | 0x1f487 | 0x1f4aa | 0x1f575 | 0x1f57a | 0x1f590 | 0x1f595
        | 0x1f596 | 0x1f645 | 0x1f646 | 0x1f647 | 0x1f64b | 0x1f64c | 0x1f64d | 0x1f64e
        | 0x1f64f | 0x1f6b4 | 0x1f6b5 | 0x1f6b6 | 0x1f926 | 0x1f937 | 0x1f938 | 0x1f939
        | 0x1f93d | 0x1f93e | 0x1f9b5 | 0x1f9b6 | 0x1f9b8 | 0x1f9b9 | 0x1f9cd | 0x1f9ce
        | 0x1f9cf | 0x1f9d1 | 0x1f9d2 | 0x1f9d3 | 0x1f9d4 | 0x1f9d5 | 0x1f9d6 | 0x1f9d7
        | 0x1f9d8 | 0x1f9d9 | 0x1f9da | 0x1f9db | 0x1f9dc | 0x1f9dd | 0x1f9de
        | 0x1f9df => {
            if w >= 0x1f3fb as wchar_t && w <= 0x1f3ff as wchar_t {
                return 1 as ::core::ffi::c_int;
            }
        }
        _ => {}
    }
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn hanguljamo_get_subclass(
    mut s: *const u_char,
) -> hanguljamo_subclass {
    match *s.offset(0isize) as ::core::ffi::c_int {
        0xe1 => {
            match *s.offset(1isize) as ::core::ffi::c_int {
                0x84 => {
                    if *s.offset(2isize) as ::core::ffi::c_int
                        >= 0x80 as ::core::ffi::c_int
                        && *s.offset(2isize) as ::core::ffi::c_int
                            <= 0x92 as ::core::ffi::c_int
                    {
                        return hanguljamo_subclass::HANGULJAMO_SUBCLASS_CHOSEONG;
                    }
                    if *s.offset(2isize) as ::core::ffi::c_int
                        >= 0x93 as ::core::ffi::c_int
                        && *s.offset(2isize) as ::core::ffi::c_int
                            <= 0xbf as ::core::ffi::c_int
                    {
                        return hanguljamo_subclass::HANGULJAMO_SUBCLASS_OLD_CHOSEONG;
                    }
                }
                0x85 => {
                    if *s.offset(2isize) as ::core::ffi::c_int
                        == 0x9f as ::core::ffi::c_int
                    {
                        return hanguljamo_subclass::HANGULJAMO_SUBCLASS_CHOSEONG_FILLER;
                    }
                    if *s.offset(2isize) as ::core::ffi::c_int
                        == 0xa0 as ::core::ffi::c_int
                    {
                        return hanguljamo_subclass::HANGULJAMO_SUBCLASS_JUNGSEONG_FILLER;
                    }
                    if *s.offset(2isize) as ::core::ffi::c_int
                        >= 0x80 as ::core::ffi::c_int
                        && *s.offset(2isize) as ::core::ffi::c_int
                            <= 0x9e as ::core::ffi::c_int
                    {
                        return hanguljamo_subclass::HANGULJAMO_SUBCLASS_OLD_CHOSEONG;
                    }
                    if *s.offset(2isize) as ::core::ffi::c_int
                        >= 0xa1 as ::core::ffi::c_int
                        && *s.offset(2isize) as ::core::ffi::c_int
                            <= 0xb5 as ::core::ffi::c_int
                    {
                        return hanguljamo_subclass::HANGULJAMO_SUBCLASS_JUNGSEONG;
                    }
                    if *s.offset(2isize) as ::core::ffi::c_int
                        >= 0xb6 as ::core::ffi::c_int
                        && *s.offset(2isize) as ::core::ffi::c_int
                            <= 0xbf as ::core::ffi::c_int
                    {
                        return hanguljamo_subclass::HANGULJAMO_SUBCLASS_OLD_JUNGSEONG;
                    }
                }
                0x86 => {
                    if *s.offset(2isize) as ::core::ffi::c_int
                        >= 0x80 as ::core::ffi::c_int
                        && *s.offset(2isize) as ::core::ffi::c_int
                            <= 0xa7 as ::core::ffi::c_int
                    {
                        return hanguljamo_subclass::HANGULJAMO_SUBCLASS_OLD_JUNGSEONG;
                    }
                    if *s.offset(2isize) as ::core::ffi::c_int
                        >= 0xa8 as ::core::ffi::c_int
                        && *s.offset(2isize) as ::core::ffi::c_int
                            <= 0xbf as ::core::ffi::c_int
                    {
                        return hanguljamo_subclass::HANGULJAMO_SUBCLASS_JONGSEONG;
                    }
                }
                0x87 => {
                    if *s.offset(2isize) as ::core::ffi::c_int
                        >= 0x80 as ::core::ffi::c_int
                        && *s.offset(2isize) as ::core::ffi::c_int
                            <= 0x82 as ::core::ffi::c_int
                    {
                        return hanguljamo_subclass::HANGULJAMO_SUBCLASS_JONGSEONG;
                    }
                    if *s.offset(2isize) as ::core::ffi::c_int
                        >= 0x83 as ::core::ffi::c_int
                        && *s.offset(2isize) as ::core::ffi::c_int
                            <= 0xbf as ::core::ffi::c_int
                    {
                        return hanguljamo_subclass::HANGULJAMO_SUBCLASS_OLD_JONGSEONG;
                    }
                }
                _ => {}
            }
        }
        0xea => {
            if *s.offset(1isize) as ::core::ffi::c_int == 0xa5 as ::core::ffi::c_int
                && *s.offset(2isize) as ::core::ffi::c_int >= 0xa0 as ::core::ffi::c_int
                && *s.offset(2isize) as ::core::ffi::c_int <= 0xbc as ::core::ffi::c_int
            {
                return hanguljamo_subclass::HANGULJAMO_SUBCLASS_EXTENDED_OLD_CHOSEONG;
            }
        }
        0xed => {
            if *s.offset(1isize) as ::core::ffi::c_int == 0x9e as ::core::ffi::c_int
                && *s.offset(2isize) as ::core::ffi::c_int >= 0xb0 as ::core::ffi::c_int
                && *s.offset(2isize) as ::core::ffi::c_int <= 0xbf as ::core::ffi::c_int
            {
                return hanguljamo_subclass::HANGULJAMO_SUBCLASS_EXTENDED_OLD_JUNGSEONG;
            }
            if *s.offset(1isize) as ::core::ffi::c_int == 0x9f as ::core::ffi::c_int {
                if *s.offset(2isize) as ::core::ffi::c_int >= 0x80 as ::core::ffi::c_int
                    && *s.offset(2isize) as ::core::ffi::c_int
                        <= 0x86 as ::core::ffi::c_int
                {
                    return hanguljamo_subclass::HANGULJAMO_SUBCLASS_EXTENDED_OLD_JUNGSEONG;
                }
                if *s.offset(2isize) as ::core::ffi::c_int >= 0x8b as ::core::ffi::c_int
                    && *s.offset(2isize) as ::core::ffi::c_int
                        <= 0xbb as ::core::ffi::c_int
                {
                    return hanguljamo_subclass::HANGULJAMO_SUBCLASS_EXTENDED_OLD_JONGSEONG;
                }
            }
        }
        _ => {}
    }
    return hanguljamo_subclass::HANGULJAMO_SUBCLASS_NOT_HANGULJAMO;
}
unsafe extern "C" fn hanguljamo_get_class(mut s: *const u_char) -> hanguljamo_class {
    match hanguljamo_get_subclass(s) {
        hanguljamo_subclass::HANGULJAMO_SUBCLASS_CHOSEONG
        | hanguljamo_subclass::HANGULJAMO_SUBCLASS_CHOSEONG_FILLER
        | hanguljamo_subclass::HANGULJAMO_SUBCLASS_OLD_CHOSEONG
        | hanguljamo_subclass::HANGULJAMO_SUBCLASS_EXTENDED_OLD_CHOSEONG => {
            return hanguljamo_class::HANGULJAMO_CLASS_CHOSEONG;
        }
        hanguljamo_subclass::HANGULJAMO_SUBCLASS_JUNGSEONG
        | hanguljamo_subclass::HANGULJAMO_SUBCLASS_JUNGSEONG_FILLER
        | hanguljamo_subclass::HANGULJAMO_SUBCLASS_OLD_JUNGSEONG
        | hanguljamo_subclass::HANGULJAMO_SUBCLASS_EXTENDED_OLD_JUNGSEONG => {
            return hanguljamo_class::HANGULJAMO_CLASS_JUNGSEONG;
        }
        hanguljamo_subclass::HANGULJAMO_SUBCLASS_JONGSEONG
        | hanguljamo_subclass::HANGULJAMO_SUBCLASS_OLD_JONGSEONG
        | hanguljamo_subclass::HANGULJAMO_SUBCLASS_EXTENDED_OLD_JONGSEONG => {
            return hanguljamo_class::HANGULJAMO_CLASS_JONGSEONG;
        }
        hanguljamo_subclass::HANGULJAMO_SUBCLASS_NOT_HANGULJAMO => {
            return hanguljamo_class::HANGULJAMO_CLASS_NOT_HANGULJAMO;
        }
        _ => {}
    }
    return hanguljamo_class::HANGULJAMO_CLASS_NOT_HANGULJAMO;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hanguljamo_check_state(
    mut p_ud: *const utf8_data,
    mut ud: *const utf8_data,
) -> hanguljamo_state {
    let mut s: *const u_char = ::core::ptr::null::<u_char>();
    if (*ud).size as ::core::ffi::c_int != 3 as ::core::ffi::c_int {
        return hanguljamo_state::HANGULJAMO_STATE_NOT_HANGULJAMO;
    }
    match hanguljamo_get_class(&raw const (*ud).data as *const u_char) {
        hanguljamo_class::HANGULJAMO_CLASS_CHOSEONG => {
            return hanguljamo_state::HANGULJAMO_STATE_CHOSEONG;
        }
        hanguljamo_class::HANGULJAMO_CLASS_JUNGSEONG => {
            if ((*p_ud).size as ::core::ffi::c_int) < 3 as ::core::ffi::c_int {
                return hanguljamo_state::HANGULJAMO_STATE_NOT_COMPOSABLE;
            }
            s = (&raw const (*p_ud).data as *const u_char)
                .offset((*p_ud).size as ::core::ffi::c_int as isize)
                .offset(-(3 as ::core::ffi::c_int as isize));
            if hanguljamo_get_class(s).0 == hanguljamo_class::HANGULJAMO_CLASS_CHOSEONG.0
            {
                return hanguljamo_state::HANGULJAMO_STATE_COMPOSABLE;
            }
            return hanguljamo_state::HANGULJAMO_STATE_NOT_COMPOSABLE;
        }
        hanguljamo_class::HANGULJAMO_CLASS_JONGSEONG => {
            if ((*p_ud).size as ::core::ffi::c_int) < 3 as ::core::ffi::c_int {
                return hanguljamo_state::HANGULJAMO_STATE_NOT_COMPOSABLE;
            }
            s = (&raw const (*p_ud).data as *const u_char)
                .offset((*p_ud).size as ::core::ffi::c_int as isize)
                .offset(-(3 as ::core::ffi::c_int as isize));
            if hanguljamo_get_class(s).0
                == hanguljamo_class::HANGULJAMO_CLASS_JUNGSEONG.0
            {
                return hanguljamo_state::HANGULJAMO_STATE_COMPOSABLE;
            }
            return hanguljamo_state::HANGULJAMO_STATE_NOT_COMPOSABLE;
        }
        hanguljamo_class::HANGULJAMO_CLASS_NOT_HANGULJAMO => {
            return hanguljamo_state::HANGULJAMO_STATE_NOT_HANGULJAMO;
        }
        _ => {}
    }
    return hanguljamo_state::HANGULJAMO_STATE_NOT_HANGULJAMO;
}
