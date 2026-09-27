use crate::format::format_skip;
pub use crate::platform::libc_bindings::bitstr_t;
use crate::platform::libc_bindings::{calloc, free, memcmp, memcpy, memset, strlen, tolower};
pub use crate::platform::libc_bindings::{size_t, u_int};
use crate::platform::xmalloc::xreallocarray;
use crate::terminal::grid::grid_default_cell;
use crate::terminal::style::{Align, Style, style_parse};
use crate::terminal::utf8::{Utf8Char, utf8_append, utf8_open, utf8_set, utf8_state};
use std::ptr;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct fuzzy_char {
    pub align: Align,
    pub ud: Utf8Char,
    pub width: u_int,
    pub offset: u_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct fuzzy_term {
    pub inverse: ::core::ffi::c_int,
    pub exact: ::core::ffi::c_int,
    pub prefix: ::core::ffi::c_int,
    pub suffix: ::core::ffi::c_int,
    pub text: *const ::core::ffi::c_char,
    pub len: size_t,
}
pub const FUZZY_BONUS_EXACT: i32 = 1000 as i32;
pub const FUZZY_BONUS_PREFIX: i32 = 200 as i32;
pub const FUZZY_BONUS_SUFFIX: i32 = 100 as i32;
pub const FUZZY_BONUS_START: i32 = 12 as i32;
pub const FUZZY_BONUS_BOUNDARY: i32 = 8 as i32;
pub const FUZZY_BONUS_CONSECUTIVE: i32 = 6 as i32;
pub const FUZZY_PENALTY_LEADING: i32 = 1 as i32;
pub const FUZZY_PENALTY_LEADING_MAX: i32 = 10 as i32;
pub const FUZZY_PENALTY_GAP: i32 = 1 as i32;
unsafe fn fuzzy_is_boundary(mut ud: *const Utf8Char) -> i32 {
    const BOUNDARY: &[u8] = b" -_/.:";
    if (*ud).len() as i32 != 1 as i32 {
        return 0 as i32;
    }
    i32::from(BOUNDARY.contains(&(*ud).first_byte()))
}
unsafe fn fuzzy_char_equal(mut a: *const Utf8Char, mut b: *const Utf8Char, mut fold: i32) -> i32 {
    if fold != 0
        && (*a).len() as i32 == 1 as i32
        && (*b).len() as i32 == 1 as i32
        && ((*a).first_byte() as i32) < 0x80 as i32
        && ((*b).first_byte() as i32) < 0x80 as i32
    {
        return (tolower((*a).first_byte() as i32) == tolower((*b).first_byte() as i32)) as i32;
    }
    return ((*a).len() as i32 == (*b).len() as i32
        && memcmp(
            (*a).as_ptr() as *const ::core::ffi::c_void,
            (*b).as_ptr() as *const ::core::ffi::c_void,
            (*a).len() as usize,
        ) == 0 as i32) as i32;
}
fn fuzzy_align(mut align: Align) -> Align {
    if align == Align::Default {
        return Align::Left;
    }
    return align;
}
unsafe fn fuzzy_add(
    mut cs: *mut *mut fuzzy_char,
    mut ncs: *mut u32,
    mut alloc: *mut u32,
    mut a: Align,
    mut ud: *const Utf8Char,
    mut widths: *mut u32,
) {
    let mut fc: *mut fuzzy_char = ptr::null_mut();
    if *ncs == *alloc {
        *alloc = if *alloc == 0 as u32 { 64 as u32 } else { *alloc * 2 };
        *cs = xreallocarray(*cs as *mut ::core::ffi::c_void, *alloc as usize, size_of::<fuzzy_char>())
            as *mut fuzzy_char;
    }
    let c2rust_fresh2 = *ncs;
    *ncs = *ncs + 1;
    fc = (*cs).offset(c2rust_fresh2 as isize);
    (*fc).align = a;
    memcpy(
        &raw mut (*fc).ud as *mut ::core::ffi::c_void,
        ud as *const ::core::ffi::c_void,
        size_of::<Utf8Char>(),
    );
    (*fc).width = (*ud).width() as u32;
    (*fc).offset = *widths.offset(a as isize);
    *widths.offset(a as isize) = *widths.offset(a as isize) + (*ud).width() as u32;
}
unsafe fn fuzzy_decode_one(
    mut cp: *const ::core::ffi::c_char,
    mut end: *const ::core::ffi::c_char,
    mut ud: *mut Utf8Char,
) -> *const ::core::ffi::c_char {
    let mut more: utf8_state = utf8_state::UTF8_MORE;
    let mut start: *const ::core::ffi::c_char = cp;
    more = utf8_open(ud, *cp as u8);
    if more.0 == utf8_state::UTF8_MORE.0 {
        loop {
            cp = cp.offset(1);
            if !(cp != end && more.0 == utf8_state::UTF8_MORE.0) {
                break;
            }
            more = utf8_append(ud, *cp as u8);
        }
        if more.0 == utf8_state::UTF8_DONE.0 {
            return cp;
        }
        cp = start;
    }
    utf8_set(ud, *cp as u8);
    return cp.offset(1 as i32 as isize);
}
unsafe fn fuzzy_scan(
    mut text: *const ::core::ffi::c_char,
    mut ncs: *mut u32,
    mut widths: *mut u32,
) -> *mut fuzzy_char {
    let mut cs: *mut fuzzy_char = ptr::null_mut();
    let mut alloc: u32 = 0 as u32;
    let mut n: u32 = 0;
    let mut leading: u32 = 0;
    let mut i: u32 = 0;
    let mut current: Align = Align::Left;
    let mut sy: Style = Style::default();
    let mut cp: *const ::core::ffi::c_char = text;
    let mut textend: *const ::core::ffi::c_char = text.offset(strlen(text) as isize);
    let mut end: *const ::core::ffi::c_char = ptr::null();
    let mut ud: Utf8Char = Utf8Char::EMPTY;
    let mut hash: Utf8Char = Utf8Char::EMPTY;
    let mut bracket: Utf8Char = Utf8Char::EMPTY;
    *ncs = 0 as u32;
    memset(
        widths as *mut ::core::ffi::c_void,
        0 as i32,
        size_of::<u32>() * (Align::AbsoluteCentre as i32 + 1 as i32) as usize,
    );
    sy = Style::from(grid_default_cell);
    utf8_set(&raw mut hash, '#' as u8);
    utf8_set(&raw mut bracket, '[' as u8);
    while *cp as i32 != '\0' as i32 {
        if *cp as i32 == '#' as i32 {
            n = 0 as u32;
            while *cp.offset(n as isize) as i32 == '#' as i32 {
                n = n + 1;
            }
            if *cp.offset(n as isize) as i32 != '[' as i32 {
                leading = if n % 2 as u32 == 0 as u32 { n / 2 } else { n / 2 + 1 };
                i = 0 as u32;
                while i < leading {
                    fuzzy_add(&raw mut cs, ncs, &raw mut alloc, current, &raw mut hash, widths);
                    i = i + 1;
                }
                cp = cp.offset(n as isize);
            } else {
                i = 0 as u32;
                while i < n / 2 {
                    fuzzy_add(&raw mut cs, ncs, &raw mut alloc, current, &raw mut hash, widths);
                    i = i + 1;
                }
                if n % 2 as u32 == 0 as u32 {
                    fuzzy_add(&raw mut cs, ncs, &raw mut alloc, current, &raw mut bracket, widths);
                    cp = cp.offset((n + 1) as isize);
                } else {
                    end = format_skip(
                        cp.offset(n as isize)
                            .offset(1 as i32 as isize),
                        b"]\0".as_ptr() as *const ::core::ffi::c_char,
                    );
                    if end.is_null() {
                        break;
                    }
                    let style_start = cp.add(n as usize + 1);
                    let style_bytes =
                        std::slice::from_raw_parts(style_start.cast(), end.offset_from(style_start) as usize);
                    if style_parse(&mut sy, grid_default_cell, style_bytes).is_ok() {
                        current = fuzzy_align(sy.align);
                    }
                    cp = end.offset(1 as i32 as isize);
                }
            }
        } else {
            cp = fuzzy_decode_one(cp, textend, &raw mut ud);
            if ud.len() as i32 == 1 as i32
                && (ud.first_byte() as i32 <= 0x1f as i32 || ud.first_byte() as i32 >= 0x7f as i32)
            {
                continue;
            }
            fuzzy_add(&raw mut cs, ncs, &raw mut alloc, current, &raw mut ud, widths);
        }
    }
    return cs;
}
unsafe fn fuzzy_column(
    mut fc: *const fuzzy_char,
    mut start: *const u32,
    mut src: *const u32,
    mut vis: *const u32,
    mut column: *mut u32,
) -> i32 {
    let mut a: Align = (*fc).align;
    if (*fc).offset < *src.offset(a as isize)
        || (*fc).offset >= *src.offset(a as isize) + *vis.offset(a as isize)
    {
        return -1 as i32;
    }
    *column = *start.offset(a as isize) + ((*fc).offset - *src.offset(a as isize));
    return 0 as i32;
}
unsafe fn fuzzy_decode(mut tok: *const ::core::ffi::c_char, mut len: usize, mut out: *mut Utf8Char) -> u32 {
    let mut cp: *const ::core::ffi::c_char = tok;
    let mut end: *const ::core::ffi::c_char = tok.offset(len as isize);
    let mut n: u32 = 0 as u32;
    while cp != end {
        let c2rust_fresh1 = n;
        n = n + 1;
        cp = fuzzy_decode_one(cp, end, out.offset(c2rust_fresh1 as isize));
    }
    return n;
}
unsafe fn fuzzy_score_positions(mut pos: *const u32, mut npos: u32, mut cs: *const fuzzy_char) -> i32 {
    let mut i: u32 = 0;
    let mut gap: u32 = 0;
    let mut span: u32 = 0;
    let mut score: i32 = 0 as i32;
    if npos == 0 as u32 {
        return 0 as i32;
    }
    if *pos.offset(0isize) == 0 as u32 {
        score += FUZZY_BONUS_START;
    } else {
        if fuzzy_is_boundary(&raw const (*cs.offset((*pos.offset(0isize) - 1) as isize)).ud) != 0 {
            score += FUZZY_BONUS_BOUNDARY;
        }
        if *pos.offset(0isize) < FUZZY_PENALTY_LEADING_MAX as u32 {
            score -= *pos.offset(0isize) as i32 * FUZZY_PENALTY_LEADING;
        } else {
            score -= FUZZY_PENALTY_LEADING_MAX * FUZZY_PENALTY_LEADING;
        }
    }
    i = 1 as u32;
    while i < npos {
        if *pos.offset(i as isize) == *pos.offset((i - 1) as isize) + 1 {
            score += FUZZY_BONUS_CONSECUTIVE;
        } else if fuzzy_is_boundary(&raw const (*cs.offset((*pos.offset(i as isize) - 1) as isize)).ud) != 0 {
            score += FUZZY_BONUS_BOUNDARY;
        }
        i = i + 1;
    }
    span = *pos.offset((npos - 1) as isize) - *pos.offset(0isize) + 1;
    gap = span - npos;
    score -= gap as i32 * FUZZY_PENALTY_GAP;
    return score;
}
unsafe fn fuzzy_match_fuzzy(
    mut tok: *const Utf8Char,
    mut toklen: u32,
    mut cs: *mut fuzzy_char,
    mut ncs: u32,
    mut fold: i32,
    mut score: *mut i32,
    mut matched: *mut ::core::ffi::c_char,
) -> i32 {
    let mut pi: u32 = 0;
    let mut ci: u32 = 0;
    let mut pos = vec![0u32; toklen as usize];
    let mut found: i32 = 0;
    let mut value: i32 = 0;
    if toklen == 0 as u32 || ncs == 0 as u32 {
        return 0 as i32;
    }
    ci = 0 as u32;
    pi = 0 as u32;
    while pi < toklen {
        while ci != ncs
            && fuzzy_char_equal(tok.offset(pi as isize), &raw mut (*cs.offset(ci as isize)).ud, fold) == 0
        {
            ci = ci + 1;
        }
        if ci == ncs {
            return 0 as i32;
        }
        let c2rust_fresh0 = ci;
        ci = ci + 1;
        pos[pi as usize] = c2rust_fresh0;
        pi = pi + 1;
    }
    ci = pos[(toklen - 1) as usize];
    pi = toklen;
    while pi > 0 as u32 {
        found = 0 as i32;
        loop {
            if fuzzy_char_equal(tok.offset((pi - 1) as isize), &raw mut (*cs.offset(ci as isize)).ud, fold) != 0
            {
                pos[(pi - 1) as usize] = ci;
                found = 1 as i32;
                break;
            } else {
                if ci == 0 as u32 {
                    break;
                }
                ci = ci - 1;
            }
        }
        if found == 0 {
            return 0 as i32;
        }
        if pi != 1 as u32 {
            ci = ci - 1;
        }
        pi = pi - 1;
    }
    value = fuzzy_score_positions(pos.as_ptr(), toklen, cs);
    *score += value;
    pi = 0 as u32;
    while pi < toklen {
        *matched.offset(pos[pi as usize] as isize) = 1 as ::core::ffi::c_char;
        pi = pi + 1;
    }
    return 1 as i32;
}
unsafe fn fuzzy_score_exact(
    mut start: u32,
    mut toklen: u32,
    mut ncs: u32,
    mut cs: *const fuzzy_char,
    mut prefix: i32,
    mut suffix: i32,
) -> i32 {
    let mut score: i32 = 0;
    score = FUZZY_BONUS_EXACT + toklen as i32 * FUZZY_BONUS_CONSECUTIVE;
    if prefix != 0 {
        score += FUZZY_BONUS_PREFIX;
    }
    if suffix != 0 {
        score += FUZZY_BONUS_SUFFIX;
    }
    if start == 0 as u32 {
        score += FUZZY_BONUS_START;
    } else if fuzzy_is_boundary(&raw const (*cs.offset((start - 1) as isize)).ud) != 0 {
        score += FUZZY_BONUS_BOUNDARY;
    }
    if start < FUZZY_PENALTY_LEADING_MAX as u32 {
        score -= start as i32 * FUZZY_PENALTY_LEADING;
    } else {
        score -= FUZZY_PENALTY_LEADING_MAX * FUZZY_PENALTY_LEADING;
    }
    if prefix == 0 && suffix == 0 {
        score -= (ncs - (start + toklen)) as i32;
    }
    return score;
}
unsafe fn fuzzy_match_exact(
    mut tok: *const Utf8Char,
    mut toklen: u32,
    mut cs: *mut fuzzy_char,
    mut ncs: u32,
    mut fold: i32,
    mut prefix: i32,
    mut suffix: i32,
    mut score: *mut i32,
    mut matched: *mut ::core::ffi::c_char,
) -> i32 {
    let mut start: u32 = 0;
    let mut end: u32 = 0;
    let mut i: u32 = 0;
    let mut j: u32 = 0;
    let mut best: u32 = 0 as u32;
    let mut ok: i32 = 0;
    let mut found: i32 = 0 as i32;
    let mut value: i32 = 0;
    let mut bestscore: i32 = 0 as i32;
    if toklen == 0 as u32 || toklen > ncs {
        return 0 as i32;
    }
    if prefix != 0 && suffix != 0 {
        if toklen != ncs {
            return 0 as i32;
        }
        start = 0 as u32;
        end = 1 as u32;
    } else if prefix != 0 {
        start = 0 as u32;
        end = 1 as u32;
    } else if suffix != 0 {
        start = ncs - toklen;
        end = start + 1;
    } else {
        start = 0 as u32;
        end = ncs - toklen + 1;
    }
    i = start;
    while i < end {
        ok = 1 as i32;
        j = 0 as u32;
        while j < toklen {
            if fuzzy_char_equal(tok.offset(j as isize), &raw mut (*cs.offset((i + j) as isize)).ud, fold) == 0 {
                ok = 0 as i32;
                break;
            } else {
                j = j + 1;
            }
        }
        if ok != 0 {
            value = fuzzy_score_exact(i, toklen, ncs, cs, prefix, suffix);
            if found == 0 || value > bestscore {
                found = 1 as i32;
                best = i;
                bestscore = value;
            }
        }
        i = i + 1;
    }
    if found == 0 {
        return 0 as i32;
    }
    *score += bestscore;
    if !matched.is_null() {
        i = 0 as u32;
        while i < toklen {
            *matched.offset((best + i) as isize) = 1 as ::core::ffi::c_char;
            i = i + 1;
        }
    }
    return 1 as i32;
}
unsafe fn fuzzy_parse_term(
    mut start: *const ::core::ffi::c_char,
    mut end: *const ::core::ffi::c_char,
    mut term: *mut fuzzy_term,
) -> i32 {
    ptr::write_bytes(term, 0, 1);
    if start == end {
        return 0 as i32;
    }
    if *start as i32 == '!' as i32 {
        (*term).inverse = 1 as i32;
        start = start.offset(1);
    }
    if start == end {
        return 0 as i32;
    }
    if *start as i32 == '\'' as i32 {
        (*term).exact = 1 as i32;
        start = start.offset(1);
    } else if *start as i32 == '^' as i32 {
        (*term).exact = 1 as i32;
        (*term).prefix = 1 as i32;
        start = start.offset(1);
    }
    if start == end {
        return 0 as i32;
    }
    if *end.offset(-1isize) as i32 == '$' as i32 {
        (*term).exact = 1 as i32;
        (*term).suffix = 1 as i32;
        end = end.offset(-1);
    }
    if start == end {
        return 0 as i32;
    }
    if (*term).inverse != 0 {
        (*term).exact = 1 as i32;
    }
    (*term).text = start;
    (*term).len = end.offset_from(start) as usize;
    return 1 as i32;
}
unsafe fn fuzzy_match_term(
    mut term: *const fuzzy_term,
    mut tok: *mut Utf8Char,
    mut cs: *mut fuzzy_char,
    mut ncs: u32,
    mut fold: i32,
    mut score: *mut i32,
    mut matched: *mut ::core::ffi::c_char,
) -> i32 {
    let mut toklen: u32 = 0;
    let mut value: i32 = 0 as i32;
    let mut matched_term: i32 = 0;
    toklen = fuzzy_decode((*term).text, (*term).len, tok);
    if (*term).exact != 0 {
        matched_term = fuzzy_match_exact(
            tok,
            toklen,
            cs,
            ncs,
            fold,
            (*term).prefix,
            (*term).suffix,
            &raw mut value,
            if (*term).inverse != 0 { ptr::null_mut() } else { matched },
        );
    } else {
        matched_term = fuzzy_match_fuzzy(
            tok,
            toklen,
            cs,
            ncs,
            fold,
            &raw mut value,
            if (*term).inverse != 0 { ptr::null_mut() } else { matched },
        );
    }
    if (*term).inverse != 0 {
        return (matched_term == 0) as i32;
    }
    if matched_term == 0 {
        return 0 as i32;
    }
    *score += value;
    return 1 as i32;
}
unsafe fn fuzzy_match_group(
    mut start: *const ::core::ffi::c_char,
    mut end: *const ::core::ffi::c_char,
    mut tok: *mut Utf8Char,
    mut cs: *mut fuzzy_char,
    mut ncs: u32,
    mut fold: i32,
    mut score: *mut i32,
    mut matched: *mut ::core::ffi::c_char,
) -> i32 {
    let mut cp: *const ::core::ffi::c_char = start;
    let mut sp: *const ::core::ffi::c_char = ptr::null();
    let mut term: fuzzy_term = fuzzy_term {
        inverse: 0,
        exact: 0,
        prefix: 0,
        suffix: 0,
        text: ptr::null(),
        len: 0,
    };
    let mut any: i32 = 0 as i32;
    *score = 0 as i32;
    while cp != end {
        while cp != end && *cp as i32 == ' ' as i32 {
            cp = cp.offset(1);
        }
        if cp == end {
            break;
        }
        sp = cp;
        while cp != end && *cp as i32 != ' ' as i32 {
            cp = cp.offset(1);
        }
        if fuzzy_parse_term(sp, cp, &raw mut term) == 0 {
            return 0 as i32;
        }
        any = 1 as i32;
        if fuzzy_match_term(&raw mut term, tok, cs, ncs, fold, score, matched) == 0 {
            return 0 as i32;
        }
    }
    return any;
}
/// Return the highlighted columns for the best matching query group, if any.
pub unsafe fn fuzzy_match(
    mut pattern: *const ::core::ffi::c_char,
    mut text: *const ::core::ffi::c_char,
    mut width: u_int,
    mut score: *mut u_int,
) -> *mut bitstr_t {
    let mut cs: *mut fuzzy_char = ptr::null_mut();
    let mut matched: Vec<::core::ffi::c_char>;
    let mut best: Vec<::core::ffi::c_char>;
    let mut tok: Vec<Utf8Char>;
    let mut mask: *mut bitstr_t = ptr::null_mut();
    let mut ncs: u32 = 0;
    let mut i: u32 = 0;
    let mut j: u32 = 0;
    let mut column: u32 = 0;
    let mut widths: [u32; 5] = [0; 5];
    let mut start: [u32; 5] = [0; 5];
    let mut src: [u32; 5] = [0; 5];
    let mut vis: [u32; 5] = [0; 5];
    let mut wl: u32 = 0;
    let mut wc: u32 = 0;
    let mut wr: u32 = 0;
    let mut wa: u32 = 0;
    let mut cp: *const ::core::ffi::c_char = ptr::null();
    let mut sp: *const ::core::ffi::c_char = ptr::null();
    let mut bestscore: i32 = 0 as i32;
    let mut groupscore: i32 = 0;
    let mut found: i32 = 0 as i32;
    let mut fold: i32 = 0;
    if width == 0 as u32 {
        return ptr::null_mut();
    }
    cp = pattern;
    while *cp as i32 == ' ' as i32 || *cp as i32 == '|' as i32 {
        cp = cp.offset(1);
    }
    if *cp as i32 == '\0' as i32 {
        if !score.is_null() {
            *score = 0 as u32;
        }
        return calloc(((width + 7) >> 3 as i32) as usize, size_of::<bitstr_t>()) as *mut bitstr_t;
    }
    fold = 1 as i32;
    cp = pattern;
    while *cp as i32 != '\0' as i32 {
        if *cp as i32 >= 'A' as i32 && *cp as i32 <= 'Z' as i32 {
            fold = 0 as i32;
            break;
        } else {
            cp = cp.offset(1);
        }
    }
    cs = fuzzy_scan(text, &raw mut ncs, &raw mut widths as *mut u32);
    matched = vec![0; ncs.max(1) as usize];
    best = matched.clone();
    tok = vec![Utf8Char::EMPTY; strlen(pattern) + 1];
    cp = pattern;
    while *cp as i32 != '\0' as i32 {
        while *cp as i32 == ' ' as i32 || *cp as i32 == '|' as i32 {
            cp = cp.offset(1);
        }
        if *cp as i32 == '\0' as i32 {
            break;
        }
        sp = cp;
        while *cp as i32 != '\0' as i32 && *cp as i32 != '|' as i32 {
            cp = cp.offset(1);
        }
        matched.fill(0);
        if fuzzy_match_group(sp, cp, tok.as_mut_ptr(), cs, ncs, fold, &raw mut groupscore, matched.as_mut_ptr())
            != 0
        {
            if found == 0 || groupscore > bestscore {
                found = 1 as i32;
                bestscore = groupscore;
                best.copy_from_slice(&matched);
            }
        }
    }
    if found == 0 {
        free(cs as *mut ::core::ffi::c_void);
        return ptr::null_mut();
    }
    wl = widths[Align::Left as usize];
    wc = widths[Align::Centre as usize];
    wr = widths[Align::Right as usize];
    wa = widths[Align::AbsoluteCentre as usize];
    while wl + wc + wr > width {
        if wc > 0 as u32 {
            wc = wc - 1;
        } else if wr > 0 as u32 {
            wr = wr - 1;
        } else {
            wl = wl - 1;
        }
    }
    if wa > width {
        wa = width;
    }
    start[Align::Left as usize] = 0 as u32;
    src[Align::Left as usize] = 0 as u32;
    vis[Align::Left as usize] = wl;
    start[Align::Right as usize] = width - wr;
    src[Align::Right as usize] = widths[Align::Right as usize] - wr;
    vis[Align::Right as usize] = wr;
    start[Align::Centre as usize] = wl + (width - wr - wl) / 2 - wc / 2;
    src[Align::Centre as usize] = widths[Align::Centre as usize] / 2 - wc / 2;
    vis[Align::Centre as usize] = wc;
    start[Align::AbsoluteCentre as usize] = (width - wa) / 2;
    src[Align::AbsoluteCentre as usize] = 0 as u32;
    vis[Align::AbsoluteCentre as usize] = wa;
    mask = calloc(((width + 7) >> 3 as i32) as usize, size_of::<bitstr_t>()) as *mut bitstr_t;
    i = 0 as u32;
    while i < ncs {
        if best[i as usize] != 0 {
            if fuzzy_column(
                cs.offset(i as isize),
                &raw mut start as *mut u32,
                &raw mut src as *mut u32,
                &raw mut vis as *mut u32,
                &raw mut column,
            ) == 0 as i32
            {
                j = 0 as u32;
                while j < (*cs.offset(i as isize)).width && column + j < width {
                    let bit = column + j;
                    *mask.offset((bit >> 3 as i32) as isize) = (*mask.offset((bit >> 3 as i32) as isize) as i32
                        | (1 as i32) << (bit & 0x7 as u32))
                        as bitstr_t;
                    j = j + 1;
                }
            }
        }
        i = i + 1;
    }
    free(cs as *mut ::core::ffi::c_void);
    if !score.is_null() {
        *score = if bestscore < 0 as i32 {
            0 as u32
        } else {
            bestscore as u32
        };
    }
    return mask;
}
