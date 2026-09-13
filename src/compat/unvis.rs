pub type __u_char = ::core::ffi::c_uchar;
pub type u_char = __u_char;
pub type ssize_t = isize;
pub type size_t = usize;
pub const UNVIS_VALID: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const UNVIS_VALIDPUSH: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub const UNVIS_NOCHAR: ::core::ffi::c_int = 3 as ::core::ffi::c_int;
pub const UNVIS_SYNBAD: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
pub const UNVIS_END: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const S_GROUND: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const S_START: ::core::ffi::c_int = 1;
pub const S_META: ::core::ffi::c_int = 2;
pub const S_META1: ::core::ffi::c_int = 3;
pub const S_CTRL: ::core::ffi::c_int = 4;
pub const S_OCTAL2: ::core::ffi::c_int = 5;
pub const S_OCTAL3: ::core::ffi::c_int = 6;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn unvis(
    mut cp: *mut ::core::ffi::c_char,
    mut c: ::core::ffi::c_char,
    mut astate: *mut ::core::ffi::c_int,
    mut flag: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    if flag & UNVIS_END != 0 {
        if *astate == S_OCTAL2 || *astate == S_OCTAL3 {
            *astate = S_GROUND;
            return UNVIS_VALID;
        }
        return if *astate == S_GROUND { UNVIS_NOCHAR } else { UNVIS_SYNBAD };
    }
    match *astate {
        S_GROUND => {
            *cp = 0 as ::core::ffi::c_char;
            if c as ::core::ffi::c_int == '\\' as ::core::ffi::c_int {
                *astate = S_START;
                return 0 as ::core::ffi::c_int;
            }
            *cp = c;
            return UNVIS_VALID;
        }
        S_START => {
            match c as ::core::ffi::c_int {
                92 => {
                    *cp = c;
                    *astate = S_GROUND;
                    return UNVIS_VALID;
                }
                48 | 49 | 50 | 51 | 52 | 53 | 54 | 55 => {
                    *cp = (c as ::core::ffi::c_int - '0' as ::core::ffi::c_int)
                        as ::core::ffi::c_char;
                    *astate = S_OCTAL2;
                    return 0 as ::core::ffi::c_int;
                }
                77 => {
                    *cp = 0o200 as ::core::ffi::c_int as ::core::ffi::c_char;
                    *astate = S_META;
                    return 0 as ::core::ffi::c_int;
                }
                94 => {
                    *astate = S_CTRL;
                    return 0 as ::core::ffi::c_int;
                }
                110 => {
                    *cp = '\n' as ::core::ffi::c_char;
                    *astate = S_GROUND;
                    return UNVIS_VALID;
                }
                114 => {
                    *cp = '\r' as ::core::ffi::c_char;
                    *astate = S_GROUND;
                    return UNVIS_VALID;
                }
                98 => {
                    *cp = '\u{8}' as ::core::ffi::c_char;
                    *astate = S_GROUND;
                    return UNVIS_VALID;
                }
                97 => {
                    *cp = '\u{7}' as ::core::ffi::c_char;
                    *astate = S_GROUND;
                    return UNVIS_VALID;
                }
                118 => {
                    *cp = '\u{b}' as ::core::ffi::c_char;
                    *astate = S_GROUND;
                    return UNVIS_VALID;
                }
                116 => {
                    *cp = '\t' as ::core::ffi::c_char;
                    *astate = S_GROUND;
                    return UNVIS_VALID;
                }
                102 => {
                    *cp = '\u{c}' as ::core::ffi::c_char;
                    *astate = S_GROUND;
                    return UNVIS_VALID;
                }
                115 => {
                    *cp = ' ' as ::core::ffi::c_char;
                    *astate = S_GROUND;
                    return UNVIS_VALID;
                }
                69 => {
                    *cp = '\u{1b}' as ::core::ffi::c_char;
                    *astate = S_GROUND;
                    return UNVIS_VALID;
                }
                10 => {
                    *astate = S_GROUND;
                    return UNVIS_NOCHAR;
                }
                36 => {
                    *astate = S_GROUND;
                    return UNVIS_NOCHAR;
                }
                _ => {}
            }
            *astate = S_GROUND;
            return UNVIS_SYNBAD;
        }
        S_META => {
            if c as ::core::ffi::c_int == '-' as ::core::ffi::c_int {
                *astate = S_META1;
            } else if c as ::core::ffi::c_int == '^' as ::core::ffi::c_int {
                *astate = S_CTRL;
            } else {
                *astate = S_GROUND;
                return UNVIS_SYNBAD;
            }
            return 0 as ::core::ffi::c_int;
        }
        S_META1 => {
            *astate = S_GROUND;
            *cp = (*cp as ::core::ffi::c_int | c as ::core::ffi::c_int)
                as ::core::ffi::c_char;
            return UNVIS_VALID;
        }
        S_CTRL => {
            if c as ::core::ffi::c_int == '?' as ::core::ffi::c_int {
                *cp = (*cp as ::core::ffi::c_int | 0o177 as ::core::ffi::c_int)
                    as ::core::ffi::c_char;
            } else {
                *cp = (*cp as ::core::ffi::c_int
                    | c as ::core::ffi::c_int & 0o37 as ::core::ffi::c_int)
                    as ::core::ffi::c_char;
            }
            *astate = S_GROUND;
            return UNVIS_VALID;
        }
        S_OCTAL2 => {
            if c as u_char as ::core::ffi::c_int >= '0' as ::core::ffi::c_int
                && c as u_char as ::core::ffi::c_int <= '7' as ::core::ffi::c_int
            {
                *cp = (((*cp as ::core::ffi::c_int) << 3 as ::core::ffi::c_int)
                    + (c as ::core::ffi::c_int - '0' as ::core::ffi::c_int))
                    as ::core::ffi::c_char;
                *astate = S_OCTAL3;
                return 0 as ::core::ffi::c_int;
            }
            *astate = S_GROUND;
            return UNVIS_VALIDPUSH;
        }
        S_OCTAL3 => {
            *astate = S_GROUND;
            if c as u_char as ::core::ffi::c_int >= '0' as ::core::ffi::c_int
                && c as u_char as ::core::ffi::c_int <= '7' as ::core::ffi::c_int
            {
                *cp = (((*cp as ::core::ffi::c_int) << 3 as ::core::ffi::c_int)
                    + (c as ::core::ffi::c_int - '0' as ::core::ffi::c_int))
                    as ::core::ffi::c_char;
                return UNVIS_VALID;
            }
            return UNVIS_VALIDPUSH;
        }
        _ => {
            *astate = S_GROUND;
            return UNVIS_SYNBAD;
        }
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn strunvis(
    mut dst: *mut ::core::ffi::c_char,
    mut src: *const ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut c: ::core::ffi::c_char = 0;
    let mut start: *mut ::core::ffi::c_char = dst;
    let mut state: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    loop {
        let c2rust_fresh0 = src;
        src = src.offset(1);
        c = *c2rust_fresh0;
        if c == 0 {
            break;
        }
        loop {
            match unvis(dst, c, &raw mut state, 0 as ::core::ffi::c_int) {
                UNVIS_VALID => {
                    dst = dst.offset(1);
                    break;
                }
                UNVIS_VALIDPUSH => {
                    dst = dst.offset(1);
                }
                0 | UNVIS_NOCHAR => {
                    break;
                }
                _ => {
                    *dst = '\0' as ::core::ffi::c_char;
                    return -1 as ::core::ffi::c_int;
                }
            }
        }
    }
    if unvis(dst, c, &raw mut state, UNVIS_END) == UNVIS_VALID {
        dst = dst.offset(1);
    }
    *dst = '\0' as ::core::ffi::c_char;
    return dst.offset_from(start) as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn strnunvis(
    mut dst: *mut ::core::ffi::c_char,
    mut src: *const ::core::ffi::c_char,
    mut sz: size_t,
) -> ssize_t {
    let mut c: ::core::ffi::c_char = 0;
    let mut p: ::core::ffi::c_char = 0;
    let mut start: *mut ::core::ffi::c_char = dst;
    let mut end: *mut ::core::ffi::c_char = dst
        .offset(sz as isize)
        .offset(-(1 as ::core::ffi::c_int as isize));
    let mut state: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    if sz > 0 as size_t {
        *end = '\0' as ::core::ffi::c_char;
    }
    loop {
        let c2rust_fresh1 = src;
        src = src.offset(1);
        c = *c2rust_fresh1;
        if c == 0 {
            break;
        }
        loop {
            match unvis(&raw mut p, c, &raw mut state, 0 as ::core::ffi::c_int) {
                UNVIS_VALID => {
                    if dst < end {
                        *dst = p;
                    }
                    dst = dst.offset(1);
                    break;
                }
                UNVIS_VALIDPUSH => {
                    if dst < end {
                        *dst = p;
                    }
                    dst = dst.offset(1);
                }
                0 | UNVIS_NOCHAR => {
                    break;
                }
                _ => {
                    if dst <= end {
                        *dst = '\0' as ::core::ffi::c_char;
                    }
                    return -1 as ssize_t;
                }
            }
        }
    }
    if unvis(&raw mut p, c, &raw mut state, UNVIS_END) == UNVIS_VALID {
        if dst < end {
            *dst = p;
        }
        dst = dst.offset(1);
    }
    if dst <= end {
        *dst = '\0' as ::core::ffi::c_char;
    }
    return dst.offset_from(start) as ssize_t;
}
