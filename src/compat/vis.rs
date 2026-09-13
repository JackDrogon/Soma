unsafe extern "C" {
    unsafe fn __errno_location() -> *mut ::core::ffi::c_int;
    unsafe fn __ctype_b_loc() -> *mut *const ::core::ffi::c_ushort;
    unsafe fn memcpy(
        __dest: *mut ::core::ffi::c_void,
        __src: *const ::core::ffi::c_void,
        __n: size_t,
    ) -> *mut ::core::ffi::c_void;
    unsafe fn strlen(__s: *const ::core::ffi::c_char) -> size_t;
    unsafe fn calloc(__nmemb: size_t, __size: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn realloc(
        __ptr: *mut ::core::ffi::c_void,
        __size: size_t,
    ) -> *mut ::core::ffi::c_void;
}
pub type __u_char = ::core::ffi::c_uchar;
pub type __u_int = ::core::ffi::c_uint;
pub type u_char = __u_char;
pub type u_int = __u_int;
pub type size_t = usize;
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct C2Rust_Unnamed(pub ::core::ffi::c_uint);
impl C2Rust_Unnamed {
    pub const _ISupper: Self = Self(256);
    pub const _ISlower: Self = Self(512);
    pub const _ISalpha: Self = Self(1024);
    pub const _ISdigit: Self = Self(2048);
    pub const _ISxdigit: Self = Self(4096);
    pub const _ISspace: Self = Self(8192);
    pub const _ISprint: Self = Self(16384);
    pub const _ISgraph: Self = Self(32768);
    pub const _ISblank: Self = Self(1);
    pub const _IScntrl: Self = Self(2);
    pub const _ISpunct: Self = Self(4);
    pub const _ISalnum: Self = Self(8);
}
pub const UCHAR_MAX: ::core::ffi::c_int = __SCHAR_MAX__ * 2 as ::core::ffi::c_int
    + 1 as ::core::ffi::c_int;
pub const NULL: *mut ::core::ffi::c_void = ::core::ptr::null_mut::<
    ::core::ffi::c_void,
>();
pub const VIS_OCTAL: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const VIS_CSTYLE: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const VIS_SP: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const VIS_TAB: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const VIS_NL: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const VIS_SAFE: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const VIS_DQ: ::core::ffi::c_int = 0x200 as ::core::ffi::c_int;
pub const VIS_ALL: ::core::ffi::c_int = 0x400 as ::core::ffi::c_int;
pub const VIS_NOSLASH: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const VIS_GLOB: ::core::ffi::c_int = 0x100 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vis(
    mut dst: *mut ::core::ffi::c_char,
    mut c: ::core::ffi::c_int,
    mut flag: ::core::ffi::c_int,
    mut nextc: ::core::ffi::c_int,
) -> *mut ::core::ffi::c_char {
    if (c == '\\' as ::core::ffi::c_int || flag & VIS_ALL == 0 as ::core::ffi::c_int)
        && (c as u_int <= UCHAR_MAX as u_int
            && c as u_char as ::core::ffi::c_int & !(0x7f as ::core::ffi::c_int)
                == 0 as ::core::ffi::c_int
            && (c != '*' as ::core::ffi::c_int && c != '?' as ::core::ffi::c_int
                && c != '[' as ::core::ffi::c_int && c != '#' as ::core::ffi::c_int
                || flag & VIS_GLOB == 0 as ::core::ffi::c_int)
            && *(*__ctype_b_loc()).offset(c as u_char as ::core::ffi::c_int as isize)
                as ::core::ffi::c_int
                & C2Rust_Unnamed::_ISgraph.0 as ::core::ffi::c_int
                    as ::core::ffi::c_ushort as ::core::ffi::c_int != 0
            || flag & VIS_SP == 0 as ::core::ffi::c_int && c == ' ' as ::core::ffi::c_int
            || flag & VIS_TAB == 0 as ::core::ffi::c_int
                && c == '\t' as ::core::ffi::c_int
            || flag & VIS_NL == 0 as ::core::ffi::c_int
                && c == '\n' as ::core::ffi::c_int
            || flag & VIS_SAFE != 0
                && (c == '\u{8}' as ::core::ffi::c_int
                    || c == '\u{7}' as ::core::ffi::c_int
                    || c == '\r' as ::core::ffi::c_int
                    || *(*__ctype_b_loc())
                        .offset(c as u_char as ::core::ffi::c_int as isize)
                        as ::core::ffi::c_int
                        & C2Rust_Unnamed::_ISgraph.0 as ::core::ffi::c_int
                            as ::core::ffi::c_ushort as ::core::ffi::c_int != 0))
    {
        if c == '"' as ::core::ffi::c_int && flag & VIS_DQ != 0 as ::core::ffi::c_int
            || c == '\\' as ::core::ffi::c_int
                && flag & VIS_NOSLASH == 0 as ::core::ffi::c_int
        {
            let c2rust_fresh0 = dst;
            dst = dst.offset(1);
            *c2rust_fresh0 = '\\' as ::core::ffi::c_char;
        }
        let c2rust_fresh1 = dst;
        dst = dst.offset(1);
        *c2rust_fresh1 = c as ::core::ffi::c_char;
        *dst = '\0' as ::core::ffi::c_char;
        return dst;
    }
    '_done: {
        if flag & VIS_CSTYLE != 0 {
            match c {
                10 => {
                    let c2rust_fresh2 = dst;
                    dst = dst.offset(1);
                    *c2rust_fresh2 = '\\' as ::core::ffi::c_char;
                    let c2rust_fresh3 = dst;
                    dst = dst.offset(1);
                    *c2rust_fresh3 = 'n' as ::core::ffi::c_char;
                    break '_done;
                }
                13 => {
                    let c2rust_fresh4 = dst;
                    dst = dst.offset(1);
                    *c2rust_fresh4 = '\\' as ::core::ffi::c_char;
                    let c2rust_fresh5 = dst;
                    dst = dst.offset(1);
                    *c2rust_fresh5 = 'r' as ::core::ffi::c_char;
                    break '_done;
                }
                8 => {
                    let c2rust_fresh6 = dst;
                    dst = dst.offset(1);
                    *c2rust_fresh6 = '\\' as ::core::ffi::c_char;
                    let c2rust_fresh7 = dst;
                    dst = dst.offset(1);
                    *c2rust_fresh7 = 'b' as ::core::ffi::c_char;
                    break '_done;
                }
                7 => {
                    let c2rust_fresh8 = dst;
                    dst = dst.offset(1);
                    *c2rust_fresh8 = '\\' as ::core::ffi::c_char;
                    let c2rust_fresh9 = dst;
                    dst = dst.offset(1);
                    *c2rust_fresh9 = 'a' as ::core::ffi::c_char;
                    break '_done;
                }
                11 => {
                    let c2rust_fresh10 = dst;
                    dst = dst.offset(1);
                    *c2rust_fresh10 = '\\' as ::core::ffi::c_char;
                    let c2rust_fresh11 = dst;
                    dst = dst.offset(1);
                    *c2rust_fresh11 = 'v' as ::core::ffi::c_char;
                    break '_done;
                }
                9 => {
                    let c2rust_fresh12 = dst;
                    dst = dst.offset(1);
                    *c2rust_fresh12 = '\\' as ::core::ffi::c_char;
                    let c2rust_fresh13 = dst;
                    dst = dst.offset(1);
                    *c2rust_fresh13 = 't' as ::core::ffi::c_char;
                    break '_done;
                }
                12 => {
                    let c2rust_fresh14 = dst;
                    dst = dst.offset(1);
                    *c2rust_fresh14 = '\\' as ::core::ffi::c_char;
                    let c2rust_fresh15 = dst;
                    dst = dst.offset(1);
                    *c2rust_fresh15 = 'f' as ::core::ffi::c_char;
                    break '_done;
                }
                32 => {
                    let c2rust_fresh16 = dst;
                    dst = dst.offset(1);
                    *c2rust_fresh16 = '\\' as ::core::ffi::c_char;
                    let c2rust_fresh17 = dst;
                    dst = dst.offset(1);
                    *c2rust_fresh17 = 's' as ::core::ffi::c_char;
                    break '_done;
                }
                0 => {
                    let c2rust_fresh18 = dst;
                    dst = dst.offset(1);
                    *c2rust_fresh18 = '\\' as ::core::ffi::c_char;
                    let c2rust_fresh19 = dst;
                    dst = dst.offset(1);
                    *c2rust_fresh19 = '0' as ::core::ffi::c_char;
                    if nextc as u_char as ::core::ffi::c_int >= '0' as ::core::ffi::c_int
                        && nextc as u_char as ::core::ffi::c_int
                            <= '7' as ::core::ffi::c_int
                    {
                        let c2rust_fresh20 = dst;
                        dst = dst.offset(1);
                        *c2rust_fresh20 = '0' as ::core::ffi::c_char;
                        let c2rust_fresh21 = dst;
                        dst = dst.offset(1);
                        *c2rust_fresh21 = '0' as ::core::ffi::c_char;
                    }
                    break '_done;
                }
                _ => {}
            }
        }
        if c & 0o177 as ::core::ffi::c_int == ' ' as ::core::ffi::c_int
            || flag & VIS_OCTAL != 0
            || flag & VIS_GLOB != 0
                && (c == '*' as ::core::ffi::c_int || c == '?' as ::core::ffi::c_int
                    || c == '[' as ::core::ffi::c_int || c == '#' as ::core::ffi::c_int)
        {
            let c2rust_fresh22 = dst;
            dst = dst.offset(1);
            *c2rust_fresh22 = '\\' as ::core::ffi::c_char;
            let c2rust_fresh23 = dst;
            dst = dst.offset(1);
            *c2rust_fresh23 = ((c as u_char as ::core::ffi::c_int
                >> 6 as ::core::ffi::c_int & 0o7 as ::core::ffi::c_int)
                + '0' as ::core::ffi::c_int) as ::core::ffi::c_char;
            let c2rust_fresh24 = dst;
            dst = dst.offset(1);
            *c2rust_fresh24 = ((c as u_char as ::core::ffi::c_int
                >> 3 as ::core::ffi::c_int & 0o7 as ::core::ffi::c_int)
                + '0' as ::core::ffi::c_int) as ::core::ffi::c_char;
            let c2rust_fresh25 = dst;
            dst = dst.offset(1);
            *c2rust_fresh25 = ((c as u_char as ::core::ffi::c_int
                & 0o7 as ::core::ffi::c_int) + '0' as ::core::ffi::c_int)
                as ::core::ffi::c_char;
        } else {
            if flag & VIS_NOSLASH == 0 as ::core::ffi::c_int {
                let c2rust_fresh26 = dst;
                dst = dst.offset(1);
                *c2rust_fresh26 = '\\' as ::core::ffi::c_char;
            }
            if c & 0o200 as ::core::ffi::c_int != 0 {
                c &= 0o177 as ::core::ffi::c_int;
                let c2rust_fresh27 = dst;
                dst = dst.offset(1);
                *c2rust_fresh27 = 'M' as ::core::ffi::c_char;
            }
            if *(*__ctype_b_loc()).offset(c as u_char as ::core::ffi::c_int as isize)
                as ::core::ffi::c_int
                & C2Rust_Unnamed::_IScntrl.0 as ::core::ffi::c_int
                    as ::core::ffi::c_ushort as ::core::ffi::c_int != 0
            {
                let c2rust_fresh28 = dst;
                dst = dst.offset(1);
                *c2rust_fresh28 = '^' as ::core::ffi::c_char;
                if c == 0o177 as ::core::ffi::c_int {
                    let c2rust_fresh29 = dst;
                    dst = dst.offset(1);
                    *c2rust_fresh29 = '?' as ::core::ffi::c_char;
                } else {
                    let c2rust_fresh30 = dst;
                    dst = dst.offset(1);
                    *c2rust_fresh30 = (c + '@' as ::core::ffi::c_int)
                        as ::core::ffi::c_char;
                }
            } else {
                let c2rust_fresh31 = dst;
                dst = dst.offset(1);
                *c2rust_fresh31 = '-' as ::core::ffi::c_char;
                let c2rust_fresh32 = dst;
                dst = dst.offset(1);
                *c2rust_fresh32 = c as ::core::ffi::c_char;
            }
        }
    }
    *dst = '\0' as ::core::ffi::c_char;
    return dst;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn strvis(
    mut dst: *mut ::core::ffi::c_char,
    mut src: *const ::core::ffi::c_char,
    mut flag: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut c: ::core::ffi::c_char = 0;
    let mut start: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    start = dst;
    loop {
        c = *src;
        if c == 0 {
            break;
        }
        src = src.offset(1);
        dst = vis(dst, c as ::core::ffi::c_int, flag, *src as ::core::ffi::c_int);
    }
    *dst = '\0' as ::core::ffi::c_char;
    return dst.offset_from(start) as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn strnvis(
    mut dst: *mut ::core::ffi::c_char,
    mut src: *const ::core::ffi::c_char,
    mut siz: size_t,
    mut flag: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut start: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut end: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut tbuf: [::core::ffi::c_char; 5] = [0; 5];
    let mut c: ::core::ffi::c_int = 0;
    let mut i: ::core::ffi::c_int = 0;
    i = 0 as ::core::ffi::c_int;
    start = dst;
    end = start.offset(siz as isize).offset(-(1 as ::core::ffi::c_int as isize));
    loop {
        c = *src as ::core::ffi::c_int;
        if !(c != 0 && dst < end) {
            break;
        }
        if (c == '\\' as ::core::ffi::c_int || flag & VIS_ALL == 0 as ::core::ffi::c_int)
            && (c as u_int <= UCHAR_MAX as u_int
                && c as u_char as ::core::ffi::c_int & !(0x7f as ::core::ffi::c_int)
                    == 0 as ::core::ffi::c_int
                && (c != '*' as ::core::ffi::c_int && c != '?' as ::core::ffi::c_int
                    && c != '[' as ::core::ffi::c_int && c != '#' as ::core::ffi::c_int
                    || flag & VIS_GLOB == 0 as ::core::ffi::c_int)
                && *(*__ctype_b_loc()).offset(c as u_char as ::core::ffi::c_int as isize)
                    as ::core::ffi::c_int
                    & C2Rust_Unnamed::_ISgraph.0 as ::core::ffi::c_int
                        as ::core::ffi::c_ushort as ::core::ffi::c_int != 0
                || flag & VIS_SP == 0 as ::core::ffi::c_int
                    && c == ' ' as ::core::ffi::c_int
                || flag & VIS_TAB == 0 as ::core::ffi::c_int
                    && c == '\t' as ::core::ffi::c_int
                || flag & VIS_NL == 0 as ::core::ffi::c_int
                    && c == '\n' as ::core::ffi::c_int
                || flag & VIS_SAFE != 0
                    && (c == '\u{8}' as ::core::ffi::c_int
                        || c == '\u{7}' as ::core::ffi::c_int
                        || c == '\r' as ::core::ffi::c_int
                        || *(*__ctype_b_loc())
                            .offset(c as u_char as ::core::ffi::c_int as isize)
                            as ::core::ffi::c_int
                            & C2Rust_Unnamed::_ISgraph.0 as ::core::ffi::c_int
                                as ::core::ffi::c_ushort as ::core::ffi::c_int != 0))
        {
            if c == '"' as ::core::ffi::c_int && flag & VIS_DQ != 0 as ::core::ffi::c_int
                || c == '\\' as ::core::ffi::c_int
                    && flag & VIS_NOSLASH == 0 as ::core::ffi::c_int
            {
                if dst.offset(1 as ::core::ffi::c_int as isize) >= end {
                    i = 2 as ::core::ffi::c_int;
                    break;
                } else {
                    let c2rust_fresh33 = dst;
                    dst = dst.offset(1);
                    *c2rust_fresh33 = '\\' as ::core::ffi::c_char;
                }
            }
            i = 1 as ::core::ffi::c_int;
            let c2rust_fresh34 = dst;
            dst = dst.offset(1);
            *c2rust_fresh34 = c as ::core::ffi::c_char;
            src = src.offset(1);
        } else {
            src = src.offset(1);
            i = vis(
                    &raw mut tbuf as *mut ::core::ffi::c_char,
                    c,
                    flag,
                    *src as ::core::ffi::c_int,
                )
                .offset_from(&raw mut tbuf as *mut ::core::ffi::c_char)
                as ::core::ffi::c_int;
            if dst.offset(i as isize) <= end {
                memcpy(
                    dst as *mut ::core::ffi::c_void,
                    &raw mut tbuf as *mut ::core::ffi::c_char
                        as *const ::core::ffi::c_void,
                    i as size_t,
                );
                dst = dst.offset(i as isize);
            } else {
                src = src.offset(-1);
                break;
            }
        }
    }
    if siz > 0 as size_t {
        *dst = '\0' as ::core::ffi::c_char;
    }
    if dst.offset(i as isize) > end {
        loop {
            c = *src as ::core::ffi::c_int;
            if c == 0 {
                break;
            }
            src = src.offset(1);
            dst = dst
                .offset(
                    vis(
                            &raw mut tbuf as *mut ::core::ffi::c_char,
                            c,
                            flag,
                            *src as ::core::ffi::c_int,
                        )
                        .offset_from(&raw mut tbuf as *mut ::core::ffi::c_char) as isize,
                );
        }
    }
    return dst.offset_from(start) as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn stravis(
    mut outp: *mut *mut ::core::ffi::c_char,
    mut src: *const ::core::ffi::c_char,
    mut flag: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut buf: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut len: ::core::ffi::c_int = 0;
    let mut serrno: ::core::ffi::c_int = 0;
    buf = calloc(4 as size_t, strlen(src).wrapping_add(1 as size_t))
        as *mut ::core::ffi::c_char;
    if buf.is_null() {
        return -1 as ::core::ffi::c_int;
    }
    len = strvis(buf, src, flag);
    serrno = *__errno_location();
    *outp = realloc(
        buf as *mut ::core::ffi::c_void,
        (len + 1 as ::core::ffi::c_int) as size_t,
    ) as *mut ::core::ffi::c_char;
    if (*outp).is_null() {
        *outp = buf;
        *__errno_location() = serrno;
    }
    return len;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn strvisx(
    mut dst: *mut ::core::ffi::c_char,
    mut src: *const ::core::ffi::c_char,
    mut len: size_t,
    mut flag: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut c: ::core::ffi::c_char = 0;
    let mut start: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    start = dst;
    while len > 1 as size_t {
        c = *src;
        src = src.offset(1);
        dst = vis(dst, c as ::core::ffi::c_int, flag, *src as ::core::ffi::c_int);
        len = len.wrapping_sub(1);
    }
    if len != 0 {
        dst = vis(dst, *src as ::core::ffi::c_int, flag, '\0' as ::core::ffi::c_int);
    }
    *dst = '\0' as ::core::ffi::c_char;
    return dst.offset_from(start) as ::core::ffi::c_int;
}
pub const __SCHAR_MAX__: ::core::ffi::c_int = 127 as ::core::ffi::c_int;
