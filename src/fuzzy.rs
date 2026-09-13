unsafe extern "C" {
    unsafe fn tolower(__c: ::core::ffi::c_int) -> ::core::ffi::c_int;
    unsafe fn memcpy(
        __dest: *mut ::core::ffi::c_void,
        __src: *const ::core::ffi::c_void,
        __n: size_t,
    ) -> *mut ::core::ffi::c_void;
    unsafe fn memset(
        __s: *mut ::core::ffi::c_void,
        __c: ::core::ffi::c_int,
        __n: size_t,
    ) -> *mut ::core::ffi::c_void;
    unsafe fn memcmp(
        __s1: *const ::core::ffi::c_void,
        __s2: *const ::core::ffi::c_void,
        __n: size_t,
    ) -> ::core::ffi::c_int;
    unsafe fn strchr(
        __s: *const ::core::ffi::c_char,
        __c: ::core::ffi::c_int,
    ) -> *mut ::core::ffi::c_char;
    unsafe fn strlen(__s: *const ::core::ffi::c_char) -> size_t;
    unsafe fn calloc(__nmemb: size_t, __size: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn free(__ptr: *mut ::core::ffi::c_void);
    unsafe fn xcalloc(_: size_t, _: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xreallocarray(
        _: *mut ::core::ffi::c_void,
        _: size_t,
        _: size_t,
    ) -> *mut ::core::ffi::c_void;
    unsafe fn xstrndup(
        _: *const ::core::ffi::c_char,
        _: size_t,
    ) -> *mut ::core::ffi::c_char;
    unsafe fn format_skip(
        _: *const ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
    ) -> *const ::core::ffi::c_char;
    static grid_default_cell: grid_cell;
    unsafe fn utf8_set(_: *mut utf8_data, _: u_char);
    unsafe fn utf8_open(_: *mut utf8_data, _: u_char) -> utf8_state;
    unsafe fn utf8_append(_: *mut utf8_data, _: u_char) -> utf8_state;
    unsafe fn style_parse(
        _: *mut style,
        _: *const grid_cell,
        _: *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_int;
    unsafe fn style_set(_: *mut style, _: *const grid_cell);
}
pub type __u_char = ::core::ffi::c_uchar;
pub type __u_short = ::core::ffi::c_ushort;
pub type __u_int = ::core::ffi::c_uint;
pub type u_char = __u_char;
pub type u_short = __u_short;
pub type u_int = __u_int;
pub type size_t = usize;
pub type bitstr_t = ::core::ffi::c_uchar;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct grid_cell {
    pub data: utf8_data,
    pub attr: u_short,
    pub flags: u_char,
    pub fg: ::core::ffi::c_int,
    pub bg: ::core::ffi::c_int,
    pub us: ::core::ffi::c_int,
    pub link: u_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct utf8_data {
    pub data: [u_char; 32],
    pub have: u_char,
    pub size: u_char,
    pub width: u_char,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct style {
    pub gc: grid_cell,
    pub ignore: ::core::ffi::c_int,
    pub dim: ::core::ffi::c_int,
    pub fill: ::core::ffi::c_int,
    pub align: style_align,
    pub list: style_list,
    pub range_type: style_range_type,
    pub range_argument: u_int,
    pub range_string: [::core::ffi::c_char; 16],
    pub width: ::core::ffi::c_int,
    pub width_percentage: ::core::ffi::c_int,
    pub pad: ::core::ffi::c_int,
    pub default_type: style_default_type,
    pub link: u_int,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct style_default_type(pub ::core::ffi::c_uint);
impl style_default_type {
    pub const STYLE_DEFAULT_BASE: Self = Self(0);
    pub const STYLE_DEFAULT_PUSH: Self = Self(1);
    pub const STYLE_DEFAULT_POP: Self = Self(2);
    pub const STYLE_DEFAULT_SET: Self = Self(3);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct style_range_type(pub ::core::ffi::c_uint);
impl style_range_type {
    pub const STYLE_RANGE_NONE: Self = Self(0);
    pub const STYLE_RANGE_LEFT: Self = Self(1);
    pub const STYLE_RANGE_RIGHT: Self = Self(2);
    pub const STYLE_RANGE_PANE: Self = Self(3);
    pub const STYLE_RANGE_WINDOW: Self = Self(4);
    pub const STYLE_RANGE_SESSION: Self = Self(5);
    pub const STYLE_RANGE_USER: Self = Self(6);
    pub const STYLE_RANGE_CONTROL: Self = Self(7);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct style_list(pub ::core::ffi::c_uint);
impl style_list {
    pub const STYLE_LIST_OFF: Self = Self(0);
    pub const STYLE_LIST_ON: Self = Self(1);
    pub const STYLE_LIST_FOCUS: Self = Self(2);
    pub const STYLE_LIST_LEFT_MARKER: Self = Self(3);
    pub const STYLE_LIST_RIGHT_MARKER: Self = Self(4);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct style_align(pub ::core::ffi::c_uint);
impl style_align {
    pub const STYLE_ALIGN_DEFAULT: Self = Self(0);
    pub const STYLE_ALIGN_LEFT: Self = Self(1);
    pub const STYLE_ALIGN_CENTRE: Self = Self(2);
    pub const STYLE_ALIGN_RIGHT: Self = Self(3);
    pub const STYLE_ALIGN_ABSOLUTE_CENTRE: Self = Self(4);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct utf8_state(pub ::core::ffi::c_uint);
impl utf8_state {
    pub const UTF8_MORE: Self = Self(0);
    pub const UTF8_DONE: Self = Self(1);
    pub const UTF8_ERROR: Self = Self(2);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct fuzzy_char {
    pub align: style_align,
    pub ud: utf8_data,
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
pub const NULL: *mut ::core::ffi::c_void = ::core::ptr::null_mut::<
    ::core::ffi::c_void,
>();
pub const FUZZY_BONUS_EXACT: ::core::ffi::c_int = 1000 as ::core::ffi::c_int;
pub const FUZZY_BONUS_PREFIX: ::core::ffi::c_int = 200 as ::core::ffi::c_int;
pub const FUZZY_BONUS_SUFFIX: ::core::ffi::c_int = 100 as ::core::ffi::c_int;
pub const FUZZY_BONUS_START: ::core::ffi::c_int = 12 as ::core::ffi::c_int;
pub const FUZZY_BONUS_BOUNDARY: ::core::ffi::c_int = 8 as ::core::ffi::c_int;
pub const FUZZY_BONUS_CONSECUTIVE: ::core::ffi::c_int = 6 as ::core::ffi::c_int;
pub const FUZZY_PENALTY_LEADING: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const FUZZY_PENALTY_LEADING_MAX: ::core::ffi::c_int = 10 as ::core::ffi::c_int;
pub const FUZZY_PENALTY_GAP: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
unsafe extern "C" fn fuzzy_is_boundary(mut ud: *const utf8_data) -> ::core::ffi::c_int {
    static mut boundary: *const ::core::ffi::c_char = b" -_/.:\0".as_ptr()
        as *const ::core::ffi::c_char;
    if (*ud).size as ::core::ffi::c_int != 1 as ::core::ffi::c_int {
        return 0 as ::core::ffi::c_int;
    }
    return !(strchr(boundary, (*ud).data[0usize] as ::core::ffi::c_int)
        as *const ::core::ffi::c_char)
        .is_null() as ::core::ffi::c_int;
}
unsafe extern "C" fn fuzzy_char_equal(
    mut a: *const utf8_data,
    mut b: *const utf8_data,
    mut fold: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    if fold != 0 && (*a).size as ::core::ffi::c_int == 1 as ::core::ffi::c_int
        && (*b).size as ::core::ffi::c_int == 1 as ::core::ffi::c_int
        && ((*a).data[0usize] as ::core::ffi::c_int) < 0x80 as ::core::ffi::c_int
        && ((*b).data[0usize] as ::core::ffi::c_int) < 0x80 as ::core::ffi::c_int
    {
        return (tolower((*a).data[0usize] as ::core::ffi::c_int)
            == tolower((*b).data[0usize] as ::core::ffi::c_int)) as ::core::ffi::c_int;
    }
    return ((*a).size as ::core::ffi::c_int == (*b).size as ::core::ffi::c_int
        && memcmp(
            &raw const (*a).data as *const u_char as *const ::core::ffi::c_void,
            &raw const (*b).data as *const u_char as *const ::core::ffi::c_void,
            (*a).size as size_t,
        ) == 0 as ::core::ffi::c_int) as ::core::ffi::c_int;
}
unsafe extern "C" fn fuzzy_align(mut align: style_align) -> style_align {
    if align.0 == style_align::STYLE_ALIGN_DEFAULT.0 {
        return style_align::STYLE_ALIGN_LEFT;
    }
    return align;
}
unsafe extern "C" fn fuzzy_add(
    mut cs: *mut *mut fuzzy_char,
    mut ncs: *mut u_int,
    mut alloc: *mut u_int,
    mut a: style_align,
    mut ud: *const utf8_data,
    mut widths: *mut u_int,
) {
    let mut fc: *mut fuzzy_char = ::core::ptr::null_mut::<fuzzy_char>();
    if *ncs == *alloc {
        *alloc = if *alloc == 0 as u_int {
            64 as u_int
        } else {
            (*alloc).wrapping_mul(2 as u_int)
        };
        *cs = xreallocarray(
            *cs as *mut ::core::ffi::c_void,
            *alloc as size_t,
            ::core::mem::size_of::<fuzzy_char>(),
        ) as *mut fuzzy_char;
    }
    let c2rust_fresh2 = *ncs;
    *ncs = (*ncs).wrapping_add(1);
    fc = (*cs).offset(c2rust_fresh2 as isize);
    (*fc).align = a;
    memcpy(
        &raw mut (*fc).ud as *mut ::core::ffi::c_void,
        ud as *const ::core::ffi::c_void,
        ::core::mem::size_of::<utf8_data>(),
    );
    (*fc).width = (*ud).width as u_int;
    (*fc).offset = *widths.offset(a.0 as isize);
    *widths.offset(a.0 as isize) = (*widths.offset(a.0 as isize))
        .wrapping_add((*ud).width as u_int);
}
unsafe extern "C" fn fuzzy_decode_one(
    mut cp: *const ::core::ffi::c_char,
    mut end: *const ::core::ffi::c_char,
    mut ud: *mut utf8_data,
) -> *const ::core::ffi::c_char {
    let mut more: utf8_state = utf8_state::UTF8_MORE;
    let mut start: *const ::core::ffi::c_char = cp;
    more = utf8_open(ud, *cp as u_char);
    if more.0 == utf8_state::UTF8_MORE.0 {
        loop {
            cp = cp.offset(1);
            if !(cp != end && more.0 == utf8_state::UTF8_MORE.0) {
                break;
            }
            more = utf8_append(ud, *cp as u_char);
        }
        if more.0 == utf8_state::UTF8_DONE.0 {
            return cp;
        }
        cp = start;
    }
    utf8_set(ud, *cp as u_char);
    return cp.offset(1 as ::core::ffi::c_int as isize);
}
unsafe extern "C" fn fuzzy_scan(
    mut text: *const ::core::ffi::c_char,
    mut ncs: *mut u_int,
    mut widths: *mut u_int,
) -> *mut fuzzy_char {
    let mut cs: *mut fuzzy_char = ::core::ptr::null_mut::<fuzzy_char>();
    let mut alloc: u_int = 0 as u_int;
    let mut n: u_int = 0;
    let mut leading: u_int = 0;
    let mut i: u_int = 0;
    let mut current: style_align = style_align::STYLE_ALIGN_LEFT;
    let mut sy: style = style {
        gc: grid_cell {
            data: utf8_data {
                data: [0; 32],
                have: 0,
                size: 0,
                width: 0,
            },
            attr: 0,
            flags: 0,
            fg: 0,
            bg: 0,
            us: 0,
            link: 0,
        },
        ignore: 0,
        dim: 0,
        fill: 0,
        align: style_align::STYLE_ALIGN_DEFAULT,
        list: style_list::STYLE_LIST_OFF,
        range_type: style_range_type::STYLE_RANGE_NONE,
        range_argument: 0,
        range_string: [0; 16],
        width: 0,
        width_percentage: 0,
        pad: 0,
        default_type: style_default_type::STYLE_DEFAULT_BASE,
        link: 0,
    };
    let mut cp: *const ::core::ffi::c_char = text;
    let mut textend: *const ::core::ffi::c_char = text.offset(strlen(text) as isize);
    let mut end: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut ud: utf8_data = utf8_data {
        data: [0; 32],
        have: 0,
        size: 0,
        width: 0,
    };
    let mut hash: utf8_data = utf8_data {
        data: [0; 32],
        have: 0,
        size: 0,
        width: 0,
    };
    let mut bracket: utf8_data = utf8_data {
        data: [0; 32],
        have: 0,
        size: 0,
        width: 0,
    };
    let mut tmp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    *ncs = 0 as u_int;
    memset(
        widths as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        ::core::mem::size_of::<u_int>()
            .wrapping_mul(
                (style_align::STYLE_ALIGN_ABSOLUTE_CENTRE.0 as ::core::ffi::c_int
                    + 1 as ::core::ffi::c_int) as size_t,
            ),
    );
    style_set(&raw mut sy, &raw const grid_default_cell);
    utf8_set(&raw mut hash, '#' as u_char);
    utf8_set(&raw mut bracket, '[' as u_char);
    while *cp as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        if *cp as ::core::ffi::c_int == '#' as ::core::ffi::c_int {
            n = 0 as u_int;
            while *cp.offset(n as isize) as ::core::ffi::c_int
                == '#' as ::core::ffi::c_int
            {
                n = n.wrapping_add(1);
            }
            if *cp.offset(n as isize) as ::core::ffi::c_int != '[' as ::core::ffi::c_int
            {
                leading = if n.wrapping_rem(2 as u_int) == 0 as u_int {
                    n.wrapping_div(2 as u_int)
                } else {
                    n.wrapping_div(2 as u_int).wrapping_add(1 as u_int)
                };
                i = 0 as u_int;
                while i < leading {
                    fuzzy_add(
                        &raw mut cs,
                        ncs,
                        &raw mut alloc,
                        current,
                        &raw mut hash,
                        widths,
                    );
                    i = i.wrapping_add(1);
                }
                cp = cp.offset(n as isize);
            } else {
                i = 0 as u_int;
                while i < n.wrapping_div(2 as u_int) {
                    fuzzy_add(
                        &raw mut cs,
                        ncs,
                        &raw mut alloc,
                        current,
                        &raw mut hash,
                        widths,
                    );
                    i = i.wrapping_add(1);
                }
                if n.wrapping_rem(2 as u_int) == 0 as u_int {
                    fuzzy_add(
                        &raw mut cs,
                        ncs,
                        &raw mut alloc,
                        current,
                        &raw mut bracket,
                        widths,
                    );
                    cp = cp.offset(n.wrapping_add(1 as u_int) as isize);
                } else {
                    end = format_skip(
                        cp.offset(n as isize).offset(1 as ::core::ffi::c_int as isize),
                        b"]\0".as_ptr() as *const ::core::ffi::c_char,
                    );
                    if end.is_null() {
                        break;
                    }
                    tmp = xstrndup(
                        cp.offset(n as isize).offset(1 as ::core::ffi::c_int as isize),
                        end
                            .offset_from(
                                cp
                                    .offset(n as isize)
                                    .offset(1 as ::core::ffi::c_int as isize),
                            ) as size_t,
                    );
                    if style_parse(&raw mut sy, &raw const grid_default_cell, tmp)
                        == 0 as ::core::ffi::c_int
                    {
                        current = fuzzy_align(sy.align);
                    }
                    free(tmp as *mut ::core::ffi::c_void);
                    cp = end.offset(1 as ::core::ffi::c_int as isize);
                }
            }
        } else {
            cp = fuzzy_decode_one(cp, textend, &raw mut ud);
            if ud.size as ::core::ffi::c_int == 1 as ::core::ffi::c_int
                && (ud.data[0usize] as ::core::ffi::c_int <= 0x1f as ::core::ffi::c_int
                    || ud.data[0usize] as ::core::ffi::c_int
                        >= 0x7f as ::core::ffi::c_int)
            {
                continue;
            }
            fuzzy_add(&raw mut cs, ncs, &raw mut alloc, current, &raw mut ud, widths);
        }
    }
    return cs;
}
unsafe extern "C" fn fuzzy_column(
    mut fc: *const fuzzy_char,
    mut start: *const u_int,
    mut src: *const u_int,
    mut vis: *const u_int,
    mut column: *mut u_int,
) -> ::core::ffi::c_int {
    let mut a: style_align = (*fc).align;
    if (*fc).offset < *src.offset(a.0 as isize)
        || (*fc).offset
            >= (*src.offset(a.0 as isize)).wrapping_add(*vis.offset(a.0 as isize))
    {
        return -1 as ::core::ffi::c_int;
    }
    *column = (*start.offset(a.0 as isize))
        .wrapping_add((*fc).offset.wrapping_sub(*src.offset(a.0 as isize)));
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn fuzzy_decode(
    mut tok: *const ::core::ffi::c_char,
    mut len: size_t,
    mut out: *mut utf8_data,
) -> u_int {
    let mut cp: *const ::core::ffi::c_char = tok;
    let mut end: *const ::core::ffi::c_char = tok.offset(len as isize);
    let mut n: u_int = 0 as u_int;
    while cp != end {
        let c2rust_fresh1 = n;
        n = n.wrapping_add(1);
        cp = fuzzy_decode_one(cp, end, out.offset(c2rust_fresh1 as isize));
    }
    return n;
}
unsafe extern "C" fn fuzzy_score_positions(
    mut pos: *const u_int,
    mut npos: u_int,
    mut cs: *const fuzzy_char,
) -> ::core::ffi::c_int {
    let mut i: u_int = 0;
    let mut gap: u_int = 0;
    let mut span: u_int = 0;
    let mut score: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    if npos == 0 as u_int {
        return 0 as ::core::ffi::c_int;
    }
    if *pos.offset(0isize) == 0 as u_int {
        score += FUZZY_BONUS_START;
    } else {
        if fuzzy_is_boundary(
            &raw const (*cs
                .offset((*pos.offset(0isize)).wrapping_sub(1 as u_int) as isize))
                .ud,
        ) != 0
        {
            score += FUZZY_BONUS_BOUNDARY;
        }
        if *pos.offset(0isize) < FUZZY_PENALTY_LEADING_MAX as u_int {
            score = (score as u_int)
                .wrapping_sub(
                    (*pos.offset(0isize)).wrapping_mul(FUZZY_PENALTY_LEADING as u_int),
                ) as ::core::ffi::c_int;
        } else {
            score -= FUZZY_PENALTY_LEADING_MAX * FUZZY_PENALTY_LEADING;
        }
    }
    i = 1 as u_int;
    while i < npos {
        if *pos.offset(i as isize)
            == (*pos.offset(i.wrapping_sub(1 as u_int) as isize))
                .wrapping_add(1 as u_int)
        {
            score += FUZZY_BONUS_CONSECUTIVE;
        } else if fuzzy_is_boundary(
            &raw const (*cs
                .offset((*pos.offset(i as isize)).wrapping_sub(1 as u_int) as isize))
                .ud,
        ) != 0
        {
            score += FUZZY_BONUS_BOUNDARY;
        }
        i = i.wrapping_add(1);
    }
    span = (*pos.offset(npos.wrapping_sub(1 as u_int) as isize))
        .wrapping_sub(*pos.offset(0isize))
        .wrapping_add(1 as u_int);
    gap = span.wrapping_sub(npos);
    score = (score as u_int).wrapping_sub(gap.wrapping_mul(FUZZY_PENALTY_GAP as u_int))
        as ::core::ffi::c_int;
    return score;
}
unsafe extern "C" fn fuzzy_match_fuzzy(
    mut tok: *const utf8_data,
    mut toklen: u_int,
    mut cs: *mut fuzzy_char,
    mut ncs: u_int,
    mut fold: ::core::ffi::c_int,
    mut score: *mut ::core::ffi::c_int,
    mut matched: *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut pi: u_int = 0;
    let mut ci: u_int = 0;
    let mut pos: *mut u_int = ::core::ptr::null_mut::<u_int>();
    let mut found: ::core::ffi::c_int = 0;
    let mut value: ::core::ffi::c_int = 0;
    if toklen == 0 as u_int || ncs == 0 as u_int {
        return 0 as ::core::ffi::c_int;
    }
    pos = xcalloc(toklen as size_t, ::core::mem::size_of::<u_int>()) as *mut u_int;
    ci = 0 as u_int;
    pi = 0 as u_int;
    while pi < toklen {
        while ci != ncs
            && fuzzy_char_equal(
                tok.offset(pi as isize),
                &raw mut (*cs.offset(ci as isize)).ud,
                fold,
            ) == 0
        {
            ci = ci.wrapping_add(1);
        }
        if ci == ncs {
            free(pos as *mut ::core::ffi::c_void);
            return 0 as ::core::ffi::c_int;
        }
        let c2rust_fresh0 = ci;
        ci = ci.wrapping_add(1);
        *pos.offset(pi as isize) = c2rust_fresh0;
        pi = pi.wrapping_add(1);
    }
    ci = *pos.offset(toklen.wrapping_sub(1 as u_int) as isize);
    pi = toklen;
    while pi > 0 as u_int {
        found = 0 as ::core::ffi::c_int;
        loop {
            if fuzzy_char_equal(
                tok.offset(pi.wrapping_sub(1 as u_int) as isize),
                &raw mut (*cs.offset(ci as isize)).ud,
                fold,
            ) != 0
            {
                *pos.offset(pi.wrapping_sub(1 as u_int) as isize) = ci;
                found = 1 as ::core::ffi::c_int;
                break;
            } else {
                if ci == 0 as u_int {
                    break;
                }
                ci = ci.wrapping_sub(1);
            }
        }
        if found == 0 {
            free(pos as *mut ::core::ffi::c_void);
            return 0 as ::core::ffi::c_int;
        }
        if pi != 1 as u_int {
            ci = ci.wrapping_sub(1);
        }
        pi = pi.wrapping_sub(1);
    }
    value = fuzzy_score_positions(pos, toklen, cs);
    *score += value;
    pi = 0 as u_int;
    while pi < toklen {
        *matched.offset(*pos.offset(pi as isize) as isize) = 1 as ::core::ffi::c_char;
        pi = pi.wrapping_add(1);
    }
    free(pos as *mut ::core::ffi::c_void);
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn fuzzy_score_exact(
    mut start: u_int,
    mut toklen: u_int,
    mut ncs: u_int,
    mut cs: *const fuzzy_char,
    mut prefix: ::core::ffi::c_int,
    mut suffix: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut score: ::core::ffi::c_int = 0;
    score = (FUZZY_BONUS_EXACT as u_int)
        .wrapping_add(toklen.wrapping_mul(FUZZY_BONUS_CONSECUTIVE as u_int))
        as ::core::ffi::c_int;
    if prefix != 0 {
        score += FUZZY_BONUS_PREFIX;
    }
    if suffix != 0 {
        score += FUZZY_BONUS_SUFFIX;
    }
    if start == 0 as u_int {
        score += FUZZY_BONUS_START;
    } else if fuzzy_is_boundary(
        &raw const (*cs.offset(start.wrapping_sub(1 as u_int) as isize)).ud,
    ) != 0
    {
        score += FUZZY_BONUS_BOUNDARY;
    }
    if start < FUZZY_PENALTY_LEADING_MAX as u_int {
        score = (score as u_int)
            .wrapping_sub(start.wrapping_mul(FUZZY_PENALTY_LEADING as u_int))
            as ::core::ffi::c_int;
    } else {
        score -= FUZZY_PENALTY_LEADING_MAX * FUZZY_PENALTY_LEADING;
    }
    if prefix == 0 && suffix == 0 {
        score = (score as u_int)
            .wrapping_sub(ncs.wrapping_sub(start.wrapping_add(toklen)))
            as ::core::ffi::c_int;
    }
    return score;
}
unsafe extern "C" fn fuzzy_match_exact(
    mut tok: *const utf8_data,
    mut toklen: u_int,
    mut cs: *mut fuzzy_char,
    mut ncs: u_int,
    mut fold: ::core::ffi::c_int,
    mut prefix: ::core::ffi::c_int,
    mut suffix: ::core::ffi::c_int,
    mut score: *mut ::core::ffi::c_int,
    mut matched: *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut start: u_int = 0;
    let mut end: u_int = 0;
    let mut i: u_int = 0;
    let mut j: u_int = 0;
    let mut best: u_int = 0 as u_int;
    let mut ok: ::core::ffi::c_int = 0;
    let mut found: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut value: ::core::ffi::c_int = 0;
    let mut bestscore: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    if toklen == 0 as u_int || toklen > ncs {
        return 0 as ::core::ffi::c_int;
    }
    if prefix != 0 && suffix != 0 {
        if toklen != ncs {
            return 0 as ::core::ffi::c_int;
        }
        start = 0 as u_int;
        end = 1 as u_int;
    } else if prefix != 0 {
        start = 0 as u_int;
        end = 1 as u_int;
    } else if suffix != 0 {
        start = ncs.wrapping_sub(toklen);
        end = start.wrapping_add(1 as u_int);
    } else {
        start = 0 as u_int;
        end = ncs.wrapping_sub(toklen).wrapping_add(1 as u_int);
    }
    i = start;
    while i < end {
        ok = 1 as ::core::ffi::c_int;
        j = 0 as u_int;
        while j < toklen {
            if fuzzy_char_equal(
                tok.offset(j as isize),
                &raw mut (*cs.offset(i.wrapping_add(j) as isize)).ud,
                fold,
            ) == 0
            {
                ok = 0 as ::core::ffi::c_int;
                break;
            } else {
                j = j.wrapping_add(1);
            }
        }
        if ok != 0 {
            value = fuzzy_score_exact(i, toklen, ncs, cs, prefix, suffix);
            if found == 0 || value > bestscore {
                found = 1 as ::core::ffi::c_int;
                best = i;
                bestscore = value;
            }
        }
        i = i.wrapping_add(1);
    }
    if found == 0 {
        return 0 as ::core::ffi::c_int;
    }
    *score += bestscore;
    if !matched.is_null() {
        i = 0 as u_int;
        while i < toklen {
            *matched.offset(best.wrapping_add(i) as isize) = 1 as ::core::ffi::c_char;
            i = i.wrapping_add(1);
        }
    }
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn fuzzy_parse_term(
    mut start: *const ::core::ffi::c_char,
    mut end: *const ::core::ffi::c_char,
    mut term: *mut fuzzy_term,
) -> ::core::ffi::c_int {
    memset(
        term as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        ::core::mem::size_of::<fuzzy_term>(),
    );
    if start == end {
        return 0 as ::core::ffi::c_int;
    }
    if *start as ::core::ffi::c_int == '!' as ::core::ffi::c_int {
        (*term).inverse = 1 as ::core::ffi::c_int;
        start = start.offset(1);
    }
    if start == end {
        return 0 as ::core::ffi::c_int;
    }
    if *start as ::core::ffi::c_int == '\'' as ::core::ffi::c_int {
        (*term).exact = 1 as ::core::ffi::c_int;
        start = start.offset(1);
    } else if *start as ::core::ffi::c_int == '^' as ::core::ffi::c_int {
        (*term).exact = 1 as ::core::ffi::c_int;
        (*term).prefix = 1 as ::core::ffi::c_int;
        start = start.offset(1);
    }
    if start == end {
        return 0 as ::core::ffi::c_int;
    }
    if *end.offset(-1isize) as ::core::ffi::c_int == '$' as ::core::ffi::c_int {
        (*term).exact = 1 as ::core::ffi::c_int;
        (*term).suffix = 1 as ::core::ffi::c_int;
        end = end.offset(-1);
    }
    if start == end {
        return 0 as ::core::ffi::c_int;
    }
    if (*term).inverse != 0 {
        (*term).exact = 1 as ::core::ffi::c_int;
    }
    (*term).text = start;
    (*term).len = end.offset_from(start) as size_t;
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn fuzzy_match_term(
    mut term: *const fuzzy_term,
    mut tok: *mut utf8_data,
    mut cs: *mut fuzzy_char,
    mut ncs: u_int,
    mut fold: ::core::ffi::c_int,
    mut score: *mut ::core::ffi::c_int,
    mut matched: *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut toklen: u_int = 0;
    let mut value: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut matched_term: ::core::ffi::c_int = 0;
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
            if (*term).inverse != 0 {
                ::core::ptr::null_mut::<::core::ffi::c_char>()
            } else {
                matched
            },
        );
    } else {
        matched_term = fuzzy_match_fuzzy(
            tok,
            toklen,
            cs,
            ncs,
            fold,
            &raw mut value,
            if (*term).inverse != 0 {
                ::core::ptr::null_mut::<::core::ffi::c_char>()
            } else {
                matched
            },
        );
    }
    if (*term).inverse != 0 {
        return (matched_term == 0) as ::core::ffi::c_int;
    }
    if matched_term == 0 {
        return 0 as ::core::ffi::c_int;
    }
    *score += value;
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn fuzzy_match_group(
    mut start: *const ::core::ffi::c_char,
    mut end: *const ::core::ffi::c_char,
    mut tok: *mut utf8_data,
    mut cs: *mut fuzzy_char,
    mut ncs: u_int,
    mut fold: ::core::ffi::c_int,
    mut score: *mut ::core::ffi::c_int,
    mut matched: *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut cp: *const ::core::ffi::c_char = start;
    let mut sp: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut term: fuzzy_term = fuzzy_term {
        inverse: 0,
        exact: 0,
        prefix: 0,
        suffix: 0,
        text: ::core::ptr::null::<::core::ffi::c_char>(),
        len: 0,
    };
    let mut any: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    *score = 0 as ::core::ffi::c_int;
    while cp != end {
        while cp != end && *cp as ::core::ffi::c_int == ' ' as ::core::ffi::c_int {
            cp = cp.offset(1);
        }
        if cp == end {
            break;
        }
        sp = cp;
        while cp != end && *cp as ::core::ffi::c_int != ' ' as ::core::ffi::c_int {
            cp = cp.offset(1);
        }
        if fuzzy_parse_term(sp, cp, &raw mut term) == 0 {
            return 0 as ::core::ffi::c_int;
        }
        any = 1 as ::core::ffi::c_int;
        if fuzzy_match_term(&raw mut term, tok, cs, ncs, fold, score, matched) == 0 {
            return 0 as ::core::ffi::c_int;
        }
    }
    return any;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fuzzy_match(
    mut pattern: *const ::core::ffi::c_char,
    mut text: *const ::core::ffi::c_char,
    mut width: u_int,
    mut score: *mut u_int,
) -> *mut bitstr_t {
    let mut cs: *mut fuzzy_char = ::core::ptr::null_mut::<fuzzy_char>();
    let mut matched: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut best: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut groupmatched: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut tok: *mut utf8_data = ::core::ptr::null_mut::<utf8_data>();
    let mut mask: *mut bitstr_t = ::core::ptr::null_mut::<bitstr_t>();
    let mut ncs: u_int = 0;
    let mut i: u_int = 0;
    let mut j: u_int = 0;
    let mut column: u_int = 0;
    let mut widths: [u_int; 5] = [0; 5];
    let mut start: [u_int; 5] = [0; 5];
    let mut src: [u_int; 5] = [0; 5];
    let mut vis: [u_int; 5] = [0; 5];
    let mut wl: u_int = 0;
    let mut wc: u_int = 0;
    let mut wr: u_int = 0;
    let mut wa: u_int = 0;
    let mut cp: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut sp: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut bestscore: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut groupscore: ::core::ffi::c_int = 0;
    let mut found: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut fold: ::core::ffi::c_int = 0;
    if width == 0 as u_int {
        return ::core::ptr::null_mut::<bitstr_t>();
    }
    cp = pattern;
    while *cp as ::core::ffi::c_int == ' ' as ::core::ffi::c_int
        || *cp as ::core::ffi::c_int == '|' as ::core::ffi::c_int
    {
        cp = cp.offset(1);
    }
    if *cp as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
        if !score.is_null() {
            *score = 0 as u_int;
        }
        return calloc(
            (width.wrapping_add(7 as u_int) >> 3 as ::core::ffi::c_int) as size_t,
            ::core::mem::size_of::<bitstr_t>(),
        ) as *mut bitstr_t;
    }
    fold = 1 as ::core::ffi::c_int;
    cp = pattern;
    while *cp as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        if *cp as ::core::ffi::c_int >= 'A' as ::core::ffi::c_int
            && *cp as ::core::ffi::c_int <= 'Z' as ::core::ffi::c_int
        {
            fold = 0 as ::core::ffi::c_int;
            break;
        } else {
            cp = cp.offset(1);
        }
    }
    cs = fuzzy_scan(text, &raw mut ncs, &raw mut widths as *mut u_int);
    matched = xcalloc(
        (if ncs == 0 as u_int { 1 as u_int } else { ncs }) as size_t,
        ::core::mem::size_of::<::core::ffi::c_char>(),
    ) as *mut ::core::ffi::c_char;
    best = xcalloc(
        (if ncs == 0 as u_int { 1 as u_int } else { ncs }) as size_t,
        ::core::mem::size_of::<::core::ffi::c_char>(),
    ) as *mut ::core::ffi::c_char;
    tok = xreallocarray(
        NULL,
        strlen(pattern).wrapping_add(1 as size_t),
        ::core::mem::size_of::<utf8_data>(),
    ) as *mut utf8_data;
    cp = pattern;
    while *cp as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        while *cp as ::core::ffi::c_int == ' ' as ::core::ffi::c_int
            || *cp as ::core::ffi::c_int == '|' as ::core::ffi::c_int
        {
            cp = cp.offset(1);
        }
        if *cp as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
            break;
        }
        sp = cp;
        while *cp as ::core::ffi::c_int != '\0' as ::core::ffi::c_int
            && *cp as ::core::ffi::c_int != '|' as ::core::ffi::c_int
        {
            cp = cp.offset(1);
        }
        memset(
            matched as *mut ::core::ffi::c_void,
            0 as ::core::ffi::c_int,
            (if ncs == 0 as u_int { 1 as u_int } else { ncs }) as size_t,
        );
        groupmatched = matched;
        if fuzzy_match_group(
            sp,
            cp,
            tok,
            cs,
            ncs,
            fold,
            &raw mut groupscore,
            groupmatched,
        ) != 0
        {
            if found == 0 || groupscore > bestscore {
                found = 1 as ::core::ffi::c_int;
                bestscore = groupscore;
                memcpy(
                    best as *mut ::core::ffi::c_void,
                    matched as *const ::core::ffi::c_void,
                    (if ncs == 0 as u_int { 1 as u_int } else { ncs }) as size_t,
                );
            }
        }
    }
    free(tok as *mut ::core::ffi::c_void);
    if found == 0 {
        free(best as *mut ::core::ffi::c_void);
        free(matched as *mut ::core::ffi::c_void);
        free(cs as *mut ::core::ffi::c_void);
        return ::core::ptr::null_mut::<bitstr_t>();
    }
    wl = widths[style_align::STYLE_ALIGN_LEFT.0 as ::core::ffi::c_int as usize];
    wc = widths[style_align::STYLE_ALIGN_CENTRE.0 as ::core::ffi::c_int as usize];
    wr = widths[style_align::STYLE_ALIGN_RIGHT.0 as ::core::ffi::c_int as usize];
    wa = widths[style_align::STYLE_ALIGN_ABSOLUTE_CENTRE.0 as ::core::ffi::c_int
        as usize];
    while wl.wrapping_add(wc).wrapping_add(wr) > width {
        if wc > 0 as u_int {
            wc = wc.wrapping_sub(1);
        } else if wr > 0 as u_int {
            wr = wr.wrapping_sub(1);
        } else {
            wl = wl.wrapping_sub(1);
        }
    }
    if wa > width {
        wa = width;
    }
    start[style_align::STYLE_ALIGN_LEFT.0 as ::core::ffi::c_int as usize] = 0 as u_int;
    src[style_align::STYLE_ALIGN_LEFT.0 as ::core::ffi::c_int as usize] = 0 as u_int;
    vis[style_align::STYLE_ALIGN_LEFT.0 as ::core::ffi::c_int as usize] = wl;
    start[style_align::STYLE_ALIGN_RIGHT.0 as ::core::ffi::c_int as usize] = width
        .wrapping_sub(wr);
    src[style_align::STYLE_ALIGN_RIGHT.0 as ::core::ffi::c_int as usize] = widths[style_align::STYLE_ALIGN_RIGHT
            .0 as ::core::ffi::c_int as usize]
        .wrapping_sub(wr);
    vis[style_align::STYLE_ALIGN_RIGHT.0 as ::core::ffi::c_int as usize] = wr;
    start[style_align::STYLE_ALIGN_CENTRE.0 as ::core::ffi::c_int as usize] = wl
        .wrapping_add(width.wrapping_sub(wr).wrapping_sub(wl).wrapping_div(2 as u_int))
        .wrapping_sub(wc.wrapping_div(2 as u_int));
    src[style_align::STYLE_ALIGN_CENTRE.0 as ::core::ffi::c_int as usize] = widths[style_align::STYLE_ALIGN_CENTRE
            .0 as ::core::ffi::c_int as usize]
        .wrapping_div(2 as u_int)
        .wrapping_sub(wc.wrapping_div(2 as u_int));
    vis[style_align::STYLE_ALIGN_CENTRE.0 as ::core::ffi::c_int as usize] = wc;
    start[style_align::STYLE_ALIGN_ABSOLUTE_CENTRE.0 as ::core::ffi::c_int as usize] = width
        .wrapping_sub(wa)
        .wrapping_div(2 as u_int);
    src[style_align::STYLE_ALIGN_ABSOLUTE_CENTRE.0 as ::core::ffi::c_int as usize] = 0
        as u_int;
    vis[style_align::STYLE_ALIGN_ABSOLUTE_CENTRE.0 as ::core::ffi::c_int as usize] = wa;
    mask = calloc(
        (width.wrapping_add(7 as u_int) >> 3 as ::core::ffi::c_int) as size_t,
        ::core::mem::size_of::<bitstr_t>(),
    ) as *mut bitstr_t;
    i = 0 as u_int;
    while i < ncs {
        if *best.offset(i as isize) != 0 {
            if fuzzy_column(
                cs.offset(i as isize),
                &raw mut start as *mut u_int,
                &raw mut src as *mut u_int,
                &raw mut vis as *mut u_int,
                &raw mut column,
            ) == 0 as ::core::ffi::c_int
            {
                j = 0 as u_int;
                while j < (*cs.offset(i as isize)).width
                    && column.wrapping_add(j) < width
                {
                    *mask
                        .offset(
                            (column.wrapping_add(j) >> 3 as ::core::ffi::c_int) as isize,
                        ) = (*mask
                        .offset(
                            (column.wrapping_add(j) >> 3 as ::core::ffi::c_int) as isize,
                        ) as ::core::ffi::c_int
                        | (1 as ::core::ffi::c_int)
                            << (column.wrapping_add(j) & 0x7 as u_int)) as bitstr_t;
                    j = j.wrapping_add(1);
                }
            }
        }
        i = i.wrapping_add(1);
    }
    free(best as *mut ::core::ffi::c_void);
    free(matched as *mut ::core::ffi::c_void);
    free(cs as *mut ::core::ffi::c_void);
    if !score.is_null() {
        *score = if bestscore < 0 as ::core::ffi::c_int {
            0 as u_int
        } else {
            bestscore as u_int
        };
    }
    return mask;
}
