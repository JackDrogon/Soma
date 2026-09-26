use crate::app::log::fatalx;
use crate::platform::cstr_key::CStrKey;
use crate::platform::libc_bindings::{__ctype_b_loc, __errno_location, free, strncmp, strtoll};
pub use crate::platform::libc_bindings::{CTypeMask as C2Rust_Unnamed, int64_t, size_t, u_char};
use crate::platform::xmalloc::{xasprintf, xcalloc, xmalloc, xmemdup, xrealloc, xstrdup, xstrndup};
use std::collections::BTreeMap;
use std::ffi::CStr;
use std::ops::Bound;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct json_node {
    pub r#type: json_node_type,
    pub key: *mut ::core::ffi::c_char,
    pub parent: *mut json_node,
    pub c2rust_unnamed: C2Rust_Unnamed_2,
    pub aentry: C2Rust_Unnamed_0,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_0 {
    pub tqe_next: *mut json_node,
    pub tqe_prev: *mut *mut json_node,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union C2Rust_Unnamed_2 {
    pub str: *mut ::core::ffi::c_char,
    pub num: int64_t,
    pub boolean: ::core::ffi::c_int,
    pub fields: json_fields,
    pub members: json_members,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct json_members {
    pub tqh_first: *mut json_node,
    pub tqh_last: *mut *mut json_node,
}
/// Identity-only head: entries live in `JSON_FIELD_TREES`, keyed by this head's
/// address, so the type must stay non-zero-sized.
#[derive(Copy, Clone)]
#[repr(C)]
pub struct json_fields {
    pub anchor: u8,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct json_node_type(pub ::core::ffi::c_uint);
impl json_node_type {
    pub const NODE_STRING: Self = Self(0);
    pub const NODE_NUMBER: Self = Self(1);
    pub const NODE_BOOLEAN: Self = Self(2);
    pub const NODE_OBJECT: Self = Self(3);
    pub const NODE_ARRAY: Self = Self(4);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct json_parse_ctx {
    pub input: *const ::core::ffi::c_char,
    pub cause: *mut *mut ::core::ffi::c_char,
    pub depth: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct json_tokens {
    pub size: ::core::ffi::c_int,
    pub capacity: ::core::ffi::c_int,
    pub toks: *mut json_token,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct json_token {
    pub r#type: json_token_type,
    pub offset: ::core::ffi::c_int,
    pub len: ::core::ffi::c_int,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct json_token_type(pub ::core::ffi::c_uint);
impl json_token_type {
    pub const TOK_OPENOBJECT: Self = Self(0);
    pub const TOK_CLOSEOBJECT: Self = Self(1);
    pub const TOK_OPENARRAY: Self = Self(2);
    pub const TOK_CLOSEARRAY: Self = Self(3);
    pub const TOK_COMMA: Self = Self(4);
    pub const TOK_COLON: Self = Self(5);
    pub const TOK_QUOTE: Self = Self(6);
    pub const TOK_VALUE: Self = Self(7);
    pub const TOK_EOF: Self = Self(8);
}
pub use crate::platform::libc_bindings::NULL;
pub const ERROR_CTX_LEN: ::core::ffi::c_int = 8 as ::core::ffi::c_int;
pub const PARSE_DEPTH_MAX: ::core::ffi::c_int = 200 as ::core::ffi::c_int;

static mut JSON_FIELD_TREES: BTreeMap<usize, BTreeMap<CStrKey, *mut json_node>> = BTreeMap::new();
static mut JSON_FIELD_OWNER: BTreeMap<usize, usize> = BTreeMap::new();

unsafe extern "C" fn json_fields_next(mut elm: *mut json_node) -> *mut json_node {
    let Some(head) = (*(&raw mut JSON_FIELD_OWNER))
        .get(&(elm as usize))
        .copied()
    else {
        return ::core::ptr::null_mut();
    };
    let Some(tree) = (*(&raw mut JSON_FIELD_TREES)).get(&head) else {
        return ::core::ptr::null_mut();
    };
    return tree
        .range((Bound::Excluded(CStrKey((*elm).key)), Bound::Unbounded))
        .next()
        .map(|(_, ptr)| *ptr)
        .unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn json_fields_insert(mut head: *mut json_fields, mut elm: *mut json_node) -> *mut json_node {
    let tree = (*(&raw mut JSON_FIELD_TREES))
        .entry(head as usize)
        .or_default();
    match tree.entry(CStrKey((*elm).key)) {
        std::collections::btree_map::Entry::Occupied(occupied) => return *occupied.get(),
        std::collections::btree_map::Entry::Vacant(vacant) => {
            vacant.insert(elm);
        }
    }
    (*(&raw mut JSON_FIELD_OWNER)).insert(elm as usize, head as usize);
    return ::core::ptr::null_mut::<json_node>();
}
unsafe extern "C" fn json_fields_first(mut head: *mut json_fields) -> *mut json_node {
    let Some(tree) = (*(&raw mut JSON_FIELD_TREES)).get(&(head as usize)) else {
        return ::core::ptr::null_mut();
    };
    let ptr = tree
        .values()
        .next();
    return ptr
        .copied()
        .unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn json_fields_find(mut head: *mut json_fields, mut elm: *mut json_node) -> *mut json_node {
    return (*(&raw mut JSON_FIELD_TREES))
        .get(&(head as usize))
        .and_then(|tree| tree.get(&CStrKey((*elm).key)))
        .copied()
        .unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn json_fields_remove(mut head: *mut json_fields, mut elm: *mut json_node) -> *mut json_node {
    (*(&raw mut JSON_FIELD_OWNER)).remove(&(elm as usize));
    let trees = &raw mut JSON_FIELD_TREES;
    let empty = if let Some(tree) = (*trees).get_mut(&(head as usize)) {
        tree.remove(&CStrKey((*elm).key));
        tree.is_empty()
    } else {
        false
    };
    if empty {
        (*trees).remove(&(head as usize));
    }
    return elm;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn json_parse(
    mut input: *const ::core::ffi::c_char,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> *mut json_node {
    let mut tokens: *mut json_tokens = ::core::ptr::null_mut::<json_tokens>();
    let mut pctx: json_parse_ctx = json_parse_ctx {
        input: ::core::ptr::null::<::core::ffi::c_char>(),
        cause: ::core::ptr::null_mut::<*mut ::core::ffi::c_char>(),
        depth: 0,
    };
    if *input as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
        json_error(
            cause,
            b"empty input\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::ptr::null::<::core::ffi::c_char>(),
        );
        return ::core::ptr::null_mut::<json_node>();
    }
    tokens = json_tokenize_input(input, cause);
    if tokens.is_null() {
        return ::core::ptr::null_mut::<json_node>();
    }
    pctx.input = input;
    pctx.cause = cause;
    pctx.depth = 0 as ::core::ffi::c_int;
    return json_parse_tokens(&raw mut tokens, &raw mut pctx);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn json_find(
    mut jn: *mut json_node,
    mut key: *const ::core::ffi::c_char,
) -> *mut json_node {
    let mut node: *mut json_node = jn;
    let mut tmp: json_node = json_node {
        r#type: json_node_type(0 as ::core::ffi::c_int as ::core::ffi::c_uint),
        key: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        parent: ::core::ptr::null_mut::<json_node>(),
        c2rust_unnamed: C2Rust_Unnamed_2 {
            str: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        },
        aentry: C2Rust_Unnamed_0 {
            tqe_next: ::core::ptr::null_mut::<json_node>(),
            tqe_prev: ::core::ptr::null_mut::<*mut json_node>(),
        },
    };
    if (*jn)
        .r#type
        .0
        != json_node_type::NODE_OBJECT.0
    {
        return ::core::ptr::null_mut::<json_node>();
    }
    tmp.key = key as *mut ::core::ffi::c_char;
    return json_fields_find(
        &raw mut (*node)
            .c2rust_unnamed
            .fields,
        &raw mut tmp,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn json_array_first(mut jn: *mut json_node) -> *mut json_node {
    if (*jn)
        .r#type
        .0
        != json_node_type::NODE_ARRAY.0
    {
        return ::core::ptr::null_mut::<json_node>();
    }
    return (*jn)
        .c2rust_unnamed
        .members
        .tqh_first;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn json_array_next(mut member: *mut json_node) -> *mut json_node {
    if member.is_null()
        || (*member)
            .parent
            .is_null()
        || (*(*member).parent)
            .r#type
            .0
            != json_node_type::NODE_ARRAY.0
    {
        return ::core::ptr::null_mut::<json_node>();
    }
    return (*member)
        .aentry
        .tqe_next;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn json_get_string(
    mut jn: *mut json_node,
    mut s: *mut *const ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    if (*jn)
        .r#type
        .0
        != json_node_type::NODE_STRING.0
    {
        return -1 as ::core::ffi::c_int;
    }
    *s = (*jn)
        .c2rust_unnamed
        .str;
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn json_get_number(mut jn: *mut json_node, mut i: *mut int64_t) -> ::core::ffi::c_int {
    if (*jn)
        .r#type
        .0
        != json_node_type::NODE_NUMBER.0
    {
        return -1 as ::core::ffi::c_int;
    }
    *i = (*jn)
        .c2rust_unnamed
        .num;
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn json_get_boolean(
    mut jn: *mut json_node,
    mut b: *mut ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    if (*jn)
        .r#type
        .0
        != json_node_type::NODE_BOOLEAN.0
    {
        return -1 as ::core::ffi::c_int;
    }
    *b = (*jn)
        .c2rust_unnamed
        .boolean;
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn json_get_object(
    mut jn: *mut json_node,
    mut o: *mut *mut json_node,
) -> ::core::ffi::c_int {
    if (*jn)
        .r#type
        .0
        != json_node_type::NODE_OBJECT.0
    {
        return -1 as ::core::ffi::c_int;
    }
    *o = jn;
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn json_get_array(
    mut jn: *mut json_node,
    mut a: *mut *mut json_node,
) -> ::core::ffi::c_int {
    if (*jn)
        .r#type
        .0
        != json_node_type::NODE_ARRAY.0
    {
        return -1 as ::core::ffi::c_int;
    }
    *a = jn;
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn json_find_string(
    mut jn: *mut json_node,
    mut key: *const ::core::ffi::c_char,
    mut out: *mut *const ::core::ffi::c_char,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut field: *mut json_node = ::core::ptr::null_mut::<json_node>();
    field = json_find(jn, key) as *mut json_node;
    if field.is_null() {
        if !cause.is_null() {
            xasprintf(cause, b"key \"%s\" not found\0".as_ptr() as *const ::core::ffi::c_char, key);
        }
        return -1 as ::core::ffi::c_int;
    }
    if (*field)
        .r#type
        .0
        != json_node_type::NODE_STRING.0
    {
        if !cause.is_null() {
            xasprintf(cause, b"key \"%s\" expected a string\0".as_ptr() as *const ::core::ffi::c_char, key);
        }
        return -1 as ::core::ffi::c_int;
    }
    *out = (*field)
        .c2rust_unnamed
        .str;
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn json_find_number(
    mut jn: *mut json_node,
    mut key: *const ::core::ffi::c_char,
    mut out: *mut int64_t,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut field: *mut json_node = ::core::ptr::null_mut::<json_node>();
    field = json_find(jn, key) as *mut json_node;
    if field.is_null() {
        if !cause.is_null() {
            xasprintf(cause, b"key \"%s\" not found\0".as_ptr() as *const ::core::ffi::c_char, key);
        }
        return -1 as ::core::ffi::c_int;
    }
    if (*field)
        .r#type
        .0
        != json_node_type::NODE_NUMBER.0
    {
        if !cause.is_null() {
            xasprintf(cause, b"key \"%s\" expected a number\0".as_ptr() as *const ::core::ffi::c_char, key);
        }
        return -1 as ::core::ffi::c_int;
    }
    *out = (*field)
        .c2rust_unnamed
        .num;
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn json_find_boolean(
    mut jn: *mut json_node,
    mut key: *const ::core::ffi::c_char,
    mut out: *mut ::core::ffi::c_int,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut field: *mut json_node = ::core::ptr::null_mut::<json_node>();
    field = json_find(jn, key) as *mut json_node;
    if field.is_null() {
        if !cause.is_null() {
            xasprintf(cause, b"key \"%s\" not found\0".as_ptr() as *const ::core::ffi::c_char, key);
        }
        return -1 as ::core::ffi::c_int;
    }
    if (*field)
        .r#type
        .0
        != json_node_type::NODE_BOOLEAN.0
    {
        if !cause.is_null() {
            xasprintf(cause, b"key \"%s\" expected a boolean\0".as_ptr() as *const ::core::ffi::c_char, key);
        }
        return -1 as ::core::ffi::c_int;
    }
    *out = (*field)
        .c2rust_unnamed
        .boolean;
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn json_find_object(
    mut jn: *mut json_node,
    mut key: *const ::core::ffi::c_char,
    mut out: *mut *mut json_node,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut field: *mut json_node = ::core::ptr::null_mut::<json_node>();
    field = json_find(jn, key) as *mut json_node;
    if field.is_null() {
        if !cause.is_null() {
            xasprintf(cause, b"key \"%s\" not found\0".as_ptr() as *const ::core::ffi::c_char, key);
        }
        return -1 as ::core::ffi::c_int;
    }
    if (*field)
        .r#type
        .0
        != json_node_type::NODE_OBJECT.0
    {
        if !cause.is_null() {
            xasprintf(cause, b"key \"%s\" expected an object\0".as_ptr() as *const ::core::ffi::c_char, key);
        }
        return -1 as ::core::ffi::c_int;
    }
    *out = field;
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn json_find_array(
    mut jn: *mut json_node,
    mut key: *const ::core::ffi::c_char,
    mut out: *mut *mut json_node,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut field: *mut json_node = ::core::ptr::null_mut::<json_node>();
    field = json_find(jn, key) as *mut json_node;
    if field.is_null() {
        if !cause.is_null() {
            xasprintf(cause, b"key \"%s\" not found\0".as_ptr() as *const ::core::ffi::c_char, key);
        }
        return -1 as ::core::ffi::c_int;
    }
    if (*field)
        .r#type
        .0
        != json_node_type::NODE_ARRAY.0
    {
        if !cause.is_null() {
            xasprintf(cause, b"key \"%s\" expected an array\0".as_ptr() as *const ::core::ffi::c_char, key);
        }
        return -1 as ::core::ffi::c_int;
    }
    *out = field;
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn json_error(
    mut cause: *mut *mut ::core::ffi::c_char,
    mut reason: *const ::core::ffi::c_char,
    mut loc: *const ::core::ffi::c_char,
) {
    let mut ellipsis: *const ::core::ffi::c_char = b"...\0".as_ptr() as *const ::core::ffi::c_char;
    let mut i: ::core::ffi::c_int = 0;
    if cause.is_null() {
        return;
    }
    if loc.is_null() || *loc as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
        xasprintf(cause, b"%s\0".as_ptr() as *const ::core::ffi::c_char, reason);
        return;
    }
    i = 0 as ::core::ffi::c_int;
    while i < ERROR_CTX_LEN + 1 as ::core::ffi::c_int {
        if *loc.offset(i as isize) as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
            ellipsis = b"\0".as_ptr() as *const ::core::ffi::c_char;
            break;
        } else {
            i += 1;
        }
    }
    xasprintf(
        cause,
        b"%s: %.*s%s\0".as_ptr() as *const ::core::ffi::c_char,
        reason,
        ERROR_CTX_LEN,
        loc,
        ellipsis,
    );
}
unsafe extern "C" fn json_tokenize_input(
    mut input: *const ::core::ffi::c_char,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> *mut json_tokens {
    let mut tokens: *mut json_tokens = ::core::ptr::null_mut::<json_tokens>();
    let mut r#type: json_token_type = json_token_type::TOK_OPENOBJECT;
    let mut loc: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut start: *const ::core::ffi::c_char = input;
    let mut in_string: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut scan: ::core::ffi::c_int = 0;
    tokens = json_create_tokens();
    '_fail: {
        while *input as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
            loc = input;
            scan = 1 as ::core::ffi::c_int;
            if in_string != 0 && *input as ::core::ffi::c_int != '"' as ::core::ffi::c_int {
                r#type = json_token_type::TOK_VALUE;
            } else {
                match *input as ::core::ffi::c_int {
                    32 | 9 | 10 | 13 => {
                        input = input.offset(1);
                        continue;
                    }
                    123 => {
                        r#type = json_token_type::TOK_OPENOBJECT;
                    }
                    125 => {
                        r#type = json_token_type::TOK_CLOSEOBJECT;
                    }
                    91 => {
                        r#type = json_token_type::TOK_OPENARRAY;
                    }
                    93 => {
                        r#type = json_token_type::TOK_CLOSEARRAY;
                    }
                    34 => {
                        r#type = json_token_type::TOK_QUOTE;
                    }
                    58 => {
                        r#type = json_token_type::TOK_COLON;
                    }
                    44 => {
                        r#type = json_token_type::TOK_COMMA;
                    }
                    _ => {
                        r#type = json_token_type::TOK_VALUE;
                    }
                }
            }
            if r#type.0 == json_token_type::TOK_VALUE.0 {
                scan = json_tokenize_value(tokens, loc);
                if scan == -1 as ::core::ffi::c_int {
                    break '_fail;
                }
                input = input.offset((scan - 1 as ::core::ffi::c_int) as isize);
            }
            json_add_token(tokens, r#type, start, loc, scan);
            if r#type.0 == json_token_type::TOK_QUOTE.0 {
                in_string = (in_string == 0) as ::core::ffi::c_int;
            }
            input = input.offset(1);
        }
        json_add_token(tokens, json_token_type::TOK_EOF, start, loc, 0 as ::core::ffi::c_int);
        return tokens;
    }
    json_error(cause, b"tokenization error\0".as_ptr() as *const ::core::ffi::c_char, loc);
    json_destroy_tokens(tokens);
    return ::core::ptr::null_mut::<json_tokens>();
}
unsafe extern "C" fn json_tokenize_value(
    mut tokens: *mut json_tokens,
    mut loc: *const ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut prev: *mut json_token = ::core::ptr::null_mut::<json_token>();
    let mut i: ::core::ffi::c_int = 0;
    let mut scan: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    if (*tokens).size == 0 as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    prev = (*tokens)
        .toks
        .offset(((*tokens).size - 1 as ::core::ffi::c_int) as isize);
    if (*prev)
        .r#type
        .0
        == json_token_type::TOK_QUOTE.0
    {
        while *loc.offset(scan as isize) as ::core::ffi::c_int != '"' as ::core::ffi::c_int {
            if *loc.offset(scan as isize) as ::core::ffi::c_int == '\0' as ::core::ffi::c_int
                || (*loc.offset(scan as isize) as u_char as ::core::ffi::c_int) < 0x20 as ::core::ffi::c_int
            {
                return -1 as ::core::ffi::c_int;
            }
            if *loc.offset(scan as isize) as ::core::ffi::c_int != '\\' as ::core::ffi::c_int {
                scan += 1;
            } else {
                scan += 1;
                match *loc.offset(scan as isize) as ::core::ffi::c_int {
                    34 | 92 | 47 | 98 | 102 | 110 | 114 | 116 => {
                        scan += 1;
                    }
                    117 => {
                        i = 1 as ::core::ffi::c_int;
                        while i <= 4 as ::core::ffi::c_int {
                            if *(*__ctype_b_loc())
                                .offset(*loc.offset((scan + i) as isize) as u_char
                                    as ::core::ffi::c_int
                                    as isize) as ::core::ffi::c_int
                                & C2Rust_Unnamed::_ISxdigit.0 as ::core::ffi::c_int
                                    as ::core::ffi::c_ushort
                                    as ::core::ffi::c_int
                                == 0
                            {
                                return -1 as ::core::ffi::c_int;
                            }
                            i += 1;
                        }
                        scan += 5 as ::core::ffi::c_int;
                    }
                    _ => return -1 as ::core::ffi::c_int,
                }
            }
        }
    } else if (*prev)
        .r#type
        .0
        == json_token_type::TOK_COLON.0
    {
        loop {
            if *loc.offset(scan as isize) as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
                return -1 as ::core::ffi::c_int;
            }
            scan += 1;
            if !(*loc.offset(scan as isize) as ::core::ffi::c_int != ']' as ::core::ffi::c_int
                && *loc.offset(scan as isize) as ::core::ffi::c_int != '}' as ::core::ffi::c_int
                && *loc.offset(scan as isize) as ::core::ffi::c_int != ',' as ::core::ffi::c_int
                && *(*__ctype_b_loc())
                    .offset(*loc.offset(scan as isize) as u_char as ::core::ffi::c_int as isize)
                    as ::core::ffi::c_int
                    & C2Rust_Unnamed::_ISspace.0 as ::core::ffi::c_int as ::core::ffi::c_ushort
                        as ::core::ffi::c_int
                    == 0)
            {
                break;
            }
        }
    } else {
        return -1 as ::core::ffi::c_int;
    }
    return scan;
}
unsafe extern "C" fn json_create_tokens() -> *mut json_tokens {
    let mut tokens: *mut json_tokens = ::core::ptr::null_mut::<json_tokens>();
    tokens = xmalloc(::core::mem::size_of::<json_tokens>()) as *mut json_tokens;
    (*tokens).size = 0 as ::core::ffi::c_int;
    (*tokens).capacity = 1024 as ::core::ffi::c_int;
    (*tokens).toks = xmalloc(((*tokens).capacity as size_t).wrapping_mul(::core::mem::size_of::<json_token>()))
        as *mut json_token;
    return tokens;
}
unsafe extern "C" fn json_destroy_tokens(mut tokens: *mut json_tokens) {
    free((*tokens).toks as *mut ::core::ffi::c_void);
    (*tokens).toks = ::core::ptr::null_mut::<json_token>();
    free(tokens as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn json_add_token(
    mut tokens: *mut json_tokens,
    mut r#type: json_token_type,
    mut input: *const ::core::ffi::c_char,
    mut loc: *const ::core::ffi::c_char,
    mut len: ::core::ffi::c_int,
) {
    let mut tok: *mut json_token = ::core::ptr::null_mut::<json_token>();
    while (*tokens).size >= (*tokens).capacity {
        (*tokens).capacity *= 2 as ::core::ffi::c_int;
        (*tokens).toks = xrealloc(
            (*tokens).toks as *mut ::core::ffi::c_void,
            ::core::mem::size_of::<json_token>().wrapping_mul((*tokens).capacity as size_t),
        ) as *mut json_token;
    }
    let c2rust_fresh0 = (*tokens).size;
    (*tokens).size += 1;
    tok = (*tokens)
        .toks
        .offset(c2rust_fresh0 as isize);
    (*tok).r#type = r#type;
    (*tok).offset = loc.offset_from(input) as ::core::ffi::c_int;
    (*tok).len = len;
}
unsafe extern "C" fn json_create_node(
    mut parent: *mut json_node,
    mut r#type: json_node_type,
    mut key: *const ::core::ffi::c_char,
    mut val: *mut ::core::ffi::c_void,
) -> *mut json_node {
    let mut node: *mut json_node = ::core::ptr::null_mut::<json_node>();
    node = xcalloc(1 as size_t, ::core::mem::size_of::<json_node>()) as *mut json_node;
    (*node).parent = parent;
    if !key.is_null() {
        (*node).key = xstrdup(key);
    }
    (*node).r#type = r#type;
    if r#type.0 == json_node_type::NODE_OBJECT.0 {
        (*node)
            .c2rust_unnamed
            .fields
            .anchor = 0;
    } else if r#type.0 == json_node_type::NODE_ARRAY.0 {
        (*node)
            .c2rust_unnamed
            .members
            .tqh_first = ::core::ptr::null_mut::<json_node>();
        (*node)
            .c2rust_unnamed
            .members
            .tqh_last = &raw mut (*node)
            .c2rust_unnamed
            .members
            .tqh_first;
    }
    if !val.is_null() {
        json_assign_value(node, val);
    }
    return node;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn json_destroy_node(mut node: *mut json_node) {
    let mut field: *mut json_node = ::core::ptr::null_mut::<json_node>();
    let mut field1: *mut json_node = ::core::ptr::null_mut::<json_node>();
    let mut member: *mut json_node = ::core::ptr::null_mut::<json_node>();
    if node.is_null() {
        return;
    }
    match (*node).r#type {
        json_node_type::NODE_STRING => {
            free(
                (*node)
                    .c2rust_unnamed
                    .str as *mut ::core::ffi::c_void,
            );
        }
        json_node_type::NODE_OBJECT => {
            field = json_fields_first(
                &raw mut (*node)
                    .c2rust_unnamed
                    .fields,
            );
            while !field.is_null() && {
                field1 = json_fields_next(field);
                1 as ::core::ffi::c_int != 0
            } {
                json_fields_remove(
                    &raw mut (*node)
                        .c2rust_unnamed
                        .fields,
                    field,
                );
                json_destroy_node(field);
                field = field1;
            }
        }
        json_node_type::NODE_ARRAY => {
            while !(*node)
                .c2rust_unnamed
                .members
                .tqh_first
                .is_null()
            {
                member = (*node)
                    .c2rust_unnamed
                    .members
                    .tqh_first as *mut json_node;
                if !(*member)
                    .aentry
                    .tqe_next
                    .is_null()
                {
                    (*(*member)
                        .aentry
                        .tqe_next)
                        .aentry
                        .tqe_prev = (*member)
                        .aentry
                        .tqe_prev;
                } else {
                    (*node)
                        .c2rust_unnamed
                        .members
                        .tqh_last = (*member)
                        .aentry
                        .tqe_prev as *mut *mut json_node;
                }
                *(*member)
                    .aentry
                    .tqe_prev = (*member)
                    .aentry
                    .tqe_next;
                json_destroy_node(member);
            }
        }
        json_node_type::NODE_NUMBER | json_node_type::NODE_BOOLEAN | _ => {}
    }
    if !(*node)
        .key
        .is_null()
    {
        free((*node).key as *mut ::core::ffi::c_void);
    }
    free(node as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn json_assign_value(mut node: *mut json_node, mut val: *mut ::core::ffi::c_void) {
    let mut child: *mut json_node = val as *mut json_node;
    match (*node).r#type {
        json_node_type::NODE_STRING => {
            (*node)
                .c2rust_unnamed
                .str = val as *mut ::core::ffi::c_char;
        }
        json_node_type::NODE_NUMBER => {
            (*node)
                .c2rust_unnamed
                .num = *(val as *mut int64_t);
        }
        json_node_type::NODE_BOOLEAN => {
            (*node)
                .c2rust_unnamed
                .boolean = *(val as *mut ::core::ffi::c_int);
        }
        json_node_type::NODE_OBJECT => {
            json_fields_insert(
                &raw mut (*node)
                    .c2rust_unnamed
                    .fields,
                child,
            );
        }
        json_node_type::NODE_ARRAY => {
            (*child)
                .aentry
                .tqe_next = ::core::ptr::null_mut::<json_node>();
            (*child)
                .aentry
                .tqe_prev = (*node)
                .c2rust_unnamed
                .members
                .tqh_last as *mut *mut json_node;
            *(*node)
                .c2rust_unnamed
                .members
                .tqh_last = child as *mut json_node;
            (*node)
                .c2rust_unnamed
                .members
                .tqh_last = &raw mut (*child)
                .aentry
                .tqe_next as *mut *mut json_node;
        }
        _ => {
            fatalx(b"unknown node type\0".as_ptr() as *const ::core::ffi::c_char);
        }
    };
}
unsafe extern "C" fn json_parse_tokens(
    mut tokens: *mut *mut json_tokens,
    mut pctx: *mut json_parse_ctx,
) -> *mut json_node {
    let mut tok: *mut json_token = (**tokens).toks;
    let mut jn: *mut json_node = ::core::ptr::null_mut::<json_node>();
    if (*tok)
        .r#type
        .0
        == json_token_type::TOK_OPENOBJECT.0
    {
        jn = json_parse_object(
            &raw mut tok,
            pctx,
            ::core::ptr::null::<::core::ffi::c_char>(),
            ::core::ptr::null_mut::<json_node>(),
        );
        if !jn.is_null() {
            if (*tok)
                .r#type
                .0
                != json_token_type::TOK_EOF.0
            {
                json_error(
                    (*pctx).cause,
                    b"unexpected trailing data\0".as_ptr() as *const ::core::ffi::c_char,
                    (*pctx)
                        .input
                        .offset((*tok).offset as isize),
                );
            } else {
                json_destroy_tokens(*tokens);
                *tokens = ::core::ptr::null_mut::<json_tokens>();
                return jn;
            }
        }
    } else {
        json_error(
            (*pctx).cause,
            b"expected object\0".as_ptr() as *const ::core::ffi::c_char,
            (*pctx)
                .input
                .offset((*tok).offset as isize),
        );
    }
    if !jn.is_null() {
        json_destroy_node(jn);
    }
    json_destroy_tokens(*tokens);
    *tokens = ::core::ptr::null_mut::<json_tokens>();
    return ::core::ptr::null_mut::<json_node>();
}
unsafe extern "C" fn json_parse_key(
    mut tok: *mut *mut json_token,
    mut pctx: *mut json_parse_ctx,
) -> *mut ::core::ffi::c_char {
    let mut len: ::core::ffi::c_int = 0;
    let mut loc: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut start: *const ::core::ffi::c_char = (*pctx)
        .input
        .offset((**tok).offset as isize);
    let mut key: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if (**tok)
        .r#type
        .0
        == json_token_type::TOK_QUOTE.0
    {
        *tok = (*tok).offset(1);
        loc = (*pctx)
            .input
            .offset((**tok).offset as isize);
        len = (**tok).len;
        if (**tok)
            .r#type
            .0
            == json_token_type::TOK_VALUE.0
        {
            *tok = (*tok).offset(1);
            if (**tok)
                .r#type
                .0
                == json_token_type::TOK_QUOTE.0
            {
                key = xstrndup(loc, len as size_t);
                *tok = (*tok).offset(1);
                return key;
            }
        }
    }
    json_error((*pctx).cause, b"invalid key\0".as_ptr() as *const ::core::ffi::c_char, start);
    return ::core::ptr::null_mut::<::core::ffi::c_char>();
}
unsafe extern "C" fn json_parse_object(
    mut tok: *mut *mut json_token,
    mut pctx: *mut json_parse_ctx,
    mut key: *const ::core::ffi::c_char,
    mut parent: *mut json_node,
) -> *mut json_node {
    let mut object: *mut json_node = ::core::ptr::null_mut::<json_node>();
    let mut field: *mut json_node = ::core::ptr::null_mut::<json_node>();
    let mut fkey: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut valstr: *mut u_char = ::core::ptr::null_mut::<u_char>();
    if (**tok)
        .r#type
        .0
        != json_token_type::TOK_OPENOBJECT.0
    {
        return ::core::ptr::null_mut::<json_node>();
    }
    (*pctx).depth += 1;
    if (*pctx).depth > PARSE_DEPTH_MAX {
        json_error(
            (*pctx).cause,
            b"parse depth exceeded\0".as_ptr() as *const ::core::ffi::c_char,
            (*pctx)
                .input
                .offset((**tok).offset as isize),
        );
        return ::core::ptr::null_mut::<json_node>();
    }
    *tok = (*tok).offset(1);
    object = json_create_node(parent, json_node_type::NODE_OBJECT, key, NULL);
    '_fail: {
        while (**tok)
            .r#type
            .0
            != json_token_type::TOK_CLOSEOBJECT.0
        {
            fkey = json_parse_key(tok, pctx);
            if fkey.is_null() {
                break '_fail;
            }
            if !json_find(object, fkey).is_null() {
                json_error(
                    (*pctx).cause,
                    b"duplicate key\0".as_ptr() as *const ::core::ffi::c_char,
                    (*pctx)
                        .input
                        .offset((**tok).offset as isize),
                );
                break '_fail;
            } else if (**tok)
                .r#type
                .0
                != json_token_type::TOK_COLON.0
            {
                json_error(
                    (*pctx).cause,
                    b"missing colon\0".as_ptr() as *const ::core::ffi::c_char,
                    (*pctx)
                        .input
                        .offset((**tok).offset as isize),
                );
                break '_fail;
            } else {
                *tok = (*tok).offset(1);
                match (**tok).r#type {
                    json_token_type::TOK_QUOTE => {
                        field = json_parse_string(tok, pctx, fkey, object);
                    }
                    json_token_type::TOK_VALUE => {
                        valstr = (*pctx)
                            .input
                            .offset((**tok).offset as isize) as *mut u_char;
                        if *valstr as ::core::ffi::c_int == '-' as ::core::ffi::c_int
                            && *(*__ctype_b_loc()).offset(*valstr.offset(1isize) as ::core::ffi::c_int as isize)
                                as ::core::ffi::c_int
                                & C2Rust_Unnamed::_ISdigit.0 as ::core::ffi::c_int as ::core::ffi::c_ushort
                                    as ::core::ffi::c_int
                                != 0
                            || *(*__ctype_b_loc()).offset(*valstr as ::core::ffi::c_int as isize)
                                as ::core::ffi::c_int
                                & C2Rust_Unnamed::_ISdigit.0 as ::core::ffi::c_int as ::core::ffi::c_ushort
                                    as ::core::ffi::c_int
                                != 0
                        {
                            field = json_parse_number(tok, pctx, fkey, object);
                        } else {
                            field = json_parse_boolean(tok, pctx, fkey, object);
                        }
                    }
                    json_token_type::TOK_OPENOBJECT => {
                        field = json_parse_object(tok, pctx, fkey, object);
                    }
                    json_token_type::TOK_OPENARRAY => {
                        field = json_parse_array(tok, pctx, fkey, object);
                    }
                    _ => {
                        json_error(
                            (*pctx).cause,
                            b"unexpected value when parsing object\0".as_ptr() as *const ::core::ffi::c_char,
                            (*pctx)
                                .input
                                .offset((**tok).offset as isize),
                        );
                        break '_fail;
                    }
                }
                if field.is_null() {
                    break '_fail;
                }
                json_assign_value(object, field as *mut ::core::ffi::c_void);
                if (**tok)
                    .r#type
                    .0
                    == json_token_type::TOK_COMMA.0
                {
                    if (*(*tok).offset(1isize))
                        .r#type
                        .0
                        == json_token_type::TOK_CLOSEOBJECT.0
                    {
                        json_error(
                            (*pctx).cause,
                            b"invalid object\0".as_ptr() as *const ::core::ffi::c_char,
                            (*pctx)
                                .input
                                .offset((**tok).offset as isize),
                        );
                        break '_fail;
                    } else {
                        *tok = (*tok).offset(1);
                    }
                } else if (**tok)
                    .r#type
                    .0
                    != json_token_type::TOK_CLOSEOBJECT.0
                {
                    json_error(
                        (*pctx).cause,
                        b"invalid object\0".as_ptr() as *const ::core::ffi::c_char,
                        (*pctx)
                            .input
                            .offset((**tok).offset as isize),
                    );
                    break '_fail;
                }
                free(fkey as *mut ::core::ffi::c_void);
            }
        }
        *tok = (*tok).offset(1);
        (*pctx).depth -= 1;
        return object;
    }
    if !fkey.is_null() {
        free(fkey as *mut ::core::ffi::c_void);
    }
    json_destroy_node(object);
    return ::core::ptr::null_mut::<json_node>();
}
unsafe extern "C" fn json_parse_array(
    mut tok: *mut *mut json_token,
    mut pctx: *mut json_parse_ctx,
    mut key: *const ::core::ffi::c_char,
    mut parent: *mut json_node,
) -> *mut json_node {
    let mut array: *mut json_node = ::core::ptr::null_mut::<json_node>();
    let mut member: *mut json_node = ::core::ptr::null_mut::<json_node>();
    if (**tok)
        .r#type
        .0
        != json_token_type::TOK_OPENARRAY.0
    {
        return ::core::ptr::null_mut::<json_node>();
    }
    *tok = (*tok).offset(1);
    array = json_create_node(parent, json_node_type::NODE_ARRAY, key, NULL);
    '_fail: {
        while (**tok)
            .r#type
            .0
            != json_token_type::TOK_CLOSEARRAY.0
        {
            match (**tok).r#type {
                json_token_type::TOK_OPENOBJECT => {
                    member = json_parse_object(tok, pctx, ::core::ptr::null::<::core::ffi::c_char>(), array);
                    if member.is_null() {
                        break '_fail;
                    }
                    json_assign_value(array, member as *mut ::core::ffi::c_void);
                    if (**tok)
                        .r#type
                        .0
                        == json_token_type::TOK_COMMA.0
                    {
                        if (*(*tok).offset(1isize))
                            .r#type
                            .0
                            == json_token_type::TOK_CLOSEARRAY.0
                        {
                            json_error(
                                (*pctx).cause,
                                b"invalid array\0".as_ptr() as *const ::core::ffi::c_char,
                                (*pctx)
                                    .input
                                    .offset((**tok).offset as isize),
                            );
                            break '_fail;
                        } else {
                            *tok = (*tok).offset(1);
                        }
                    } else {
                        if (**tok)
                            .r#type
                            .0
                            == json_token_type::TOK_CLOSEARRAY.0
                        {
                            continue;
                        }
                        json_error(
                            (*pctx).cause,
                            b"invalid array\0".as_ptr() as *const ::core::ffi::c_char,
                            (*pctx)
                                .input
                                .offset((**tok).offset as isize),
                        );
                        break '_fail;
                    }
                }
                _ => {
                    json_error(
                        (*pctx).cause,
                        b"invalid array member\0".as_ptr() as *const ::core::ffi::c_char,
                        (*pctx)
                            .input
                            .offset((**tok).offset as isize),
                    );
                    break '_fail;
                }
            }
        }
        *tok = (*tok).offset(1);
        return array;
    }
    json_destroy_node(array);
    return ::core::ptr::null_mut::<json_node>();
}
unsafe extern "C" fn json_parse_string(
    mut tok: *mut *mut json_token,
    mut pctx: *mut json_parse_ctx,
    mut key: *const ::core::ffi::c_char,
    mut parent: *mut json_node,
) -> *mut json_node {
    let mut loc: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut start: *const ::core::ffi::c_char = (*pctx)
        .input
        .offset((**tok).offset as isize);
    let mut str: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut len: ::core::ffi::c_int = 0;
    if (**tok)
        .r#type
        .0
        == json_token_type::TOK_QUOTE.0
    {
        *tok = (*tok).offset(1);
        if (**tok)
            .r#type
            .0
            == json_token_type::TOK_VALUE.0
        {
            loc = (*pctx)
                .input
                .offset((**tok).offset as isize);
            len = (**tok).len;
            *tok = (*tok).offset(1);
            if (**tok)
                .r#type
                .0
                == json_token_type::TOK_QUOTE.0
            {
                *tok = (*tok).offset(1);
                str = xstrndup(loc, len as size_t);
                return json_create_node(
                    parent,
                    json_node_type::NODE_STRING,
                    key,
                    str as *mut ::core::ffi::c_void,
                );
            }
        }
    }
    json_error((*pctx).cause, b"invalid string\0".as_ptr() as *const ::core::ffi::c_char, start);
    return ::core::ptr::null_mut::<json_node>();
}
unsafe extern "C" fn json_parse_number(
    mut tok: *mut *mut json_token,
    mut pctx: *mut json_parse_ctx,
    mut key: *const ::core::ffi::c_char,
    mut parent: *mut json_node,
) -> *mut json_node {
    let mut start: *const ::core::ffi::c_char = (*pctx)
        .input
        .offset((**tok).offset as isize);
    let mut endptr: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut num: int64_t = 0;
    let mut len: ::core::ffi::c_int = (**tok).len;
    if !(*start.offset(0isize) as ::core::ffi::c_int == '0' as ::core::ffi::c_int
        && len != 1 as ::core::ffi::c_int
        || *start.offset(0isize) as ::core::ffi::c_int == '-' as ::core::ffi::c_int
            && *start.offset(1isize) as ::core::ffi::c_int == '0' as ::core::ffi::c_int
            && len != 2 as ::core::ffi::c_int)
    {
        *__errno_location() = 0 as ::core::ffi::c_int;
        num = strtoll(start, &raw mut endptr, 10 as ::core::ffi::c_int) as int64_t;
        if !(*__errno_location() != 0 as ::core::ffi::c_int
            || endptr != start.offset(len as isize) as *mut ::core::ffi::c_char)
        {
            *tok = (*tok).offset(1);
            return json_create_node(
                parent,
                json_node_type::NODE_NUMBER,
                key,
                &raw mut num as *mut ::core::ffi::c_void,
            );
        }
    }
    json_error((*pctx).cause, b"invalid number\0".as_ptr() as *const ::core::ffi::c_char, start);
    return ::core::ptr::null_mut::<json_node>();
}
unsafe extern "C" fn json_parse_boolean(
    mut tok: *mut *mut json_token,
    mut pctx: *mut json_parse_ctx,
    mut key: *const ::core::ffi::c_char,
    mut parent: *mut json_node,
) -> *mut json_node {
    let mut len: ::core::ffi::c_int = (**tok).len;
    let mut boolean: ::core::ffi::c_int = 0;
    let mut start: *const ::core::ffi::c_char = (*pctx)
        .input
        .offset((**tok).offset as isize);
    if strncmp(start, b"true\0".as_ptr() as *const ::core::ffi::c_char, len as size_t) == 0 as ::core::ffi::c_int
        && len == 4 as ::core::ffi::c_int
    {
        boolean = 1 as ::core::ffi::c_int;
    } else if strncmp(start, b"false\0".as_ptr() as *const ::core::ffi::c_char, len as size_t)
        == 0 as ::core::ffi::c_int
        && len == 5 as ::core::ffi::c_int
    {
        boolean = 0 as ::core::ffi::c_int;
    } else {
        json_error((*pctx).cause, b"invalid boolean\0".as_ptr() as *const ::core::ffi::c_char, start);
        return ::core::ptr::null_mut::<json_node>();
    }
    *tok = (*tok).offset(1);
    return json_create_node(
        parent,
        json_node_type::NODE_BOOLEAN,
        key,
        &raw mut boolean as *mut ::core::ffi::c_void,
    );
}
unsafe fn json_string_append(buffer: &mut Vec<u8>, node: *mut json_node) {
    let mut field: *mut json_node = ::core::ptr::null_mut::<json_node>();
    let mut member: *mut json_node = ::core::ptr::null_mut::<json_node>();
    let mut comma: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    match (*node).r#type {
        json_node_type::NODE_STRING => {
            buffer.push(b'"');
            buffer.extend_from_slice(
                CStr::from_ptr(
                    (*node)
                        .c2rust_unnamed
                        .str,
                )
                .to_bytes(),
            );
            buffer.push(b'"');
        }
        json_node_type::NODE_NUMBER => {
            buffer.extend_from_slice(
                (*node)
                    .c2rust_unnamed
                    .num
                    .to_string()
                    .as_bytes(),
            );
        }
        json_node_type::NODE_BOOLEAN => {
            if (*node)
                .c2rust_unnamed
                .boolean
                != 0
            {
                buffer.extend_from_slice(b"true");
            } else {
                buffer.extend_from_slice(b"false");
            }
        }
        json_node_type::NODE_OBJECT => {
            buffer.push(b'{');
            field = json_fields_first(
                &raw mut (*node)
                    .c2rust_unnamed
                    .fields,
            );
            while !field.is_null() {
                if comma != 0 {
                    buffer.push(b',');
                }
                buffer.push(b'"');
                buffer.extend_from_slice(CStr::from_ptr((*field).key).to_bytes());
                buffer.extend_from_slice(b"\":");
                json_string_append(buffer, field);
                comma = 1 as ::core::ffi::c_int;
                field = json_fields_next(field);
            }
            buffer.push(b'}');
        }
        json_node_type::NODE_ARRAY => {
            buffer.push(b'[');
            member = (*node)
                .c2rust_unnamed
                .members
                .tqh_first as *mut json_node;
            while !member.is_null() {
                if comma != 0 {
                    buffer.push(b',');
                }
                json_string_append(buffer, member);
                comma = 1 as ::core::ffi::c_int;
                member = (*member)
                    .aentry
                    .tqe_next;
            }
            buffer.push(b']');
        }
        _ => {}
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn json_to_string(node: *mut json_node) -> *mut ::core::ffi::c_char {
    if node.is_null() {
        return ::core::ptr::null_mut::<::core::ffi::c_char>();
    }

    let mut buffer = Vec::new();
    json_string_append(&mut buffer, node);
    return xmemdup(
        buffer
            .as_ptr()
            .cast(),
        buffer.len(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static JSON_TEST_LOCK: Mutex<()> = Mutex::new(());

    fn emit(input: &[u8]) -> Vec<u8> {
        let _guard = JSON_TEST_LOCK
            .lock()
            .unwrap();
        assert_eq!(input.last(), Some(&0));

        unsafe {
            let mut cause = ::core::ptr::null_mut();
            let node = json_parse(
                input
                    .as_ptr()
                    .cast(),
                &raw mut cause,
            );
            if node.is_null() {
                let message = if cause.is_null() {
                    "unknown parse error".to_string()
                } else {
                    CStr::from_ptr(cause)
                        .to_string_lossy()
                        .into_owned()
                };
                free(cause.cast());
                panic!("failed to parse test input: {message}");
            }

            let output = json_to_string(node);
            assert!(!output.is_null());
            let bytes = CStr::from_ptr(output)
                .to_bytes()
                .to_vec();
            free(output.cast());
            json_destroy_node(node);
            bytes
        }
    }

    #[test]
    fn emits_strings_and_booleans_without_changing_escapes() {
        assert_eq!(
            emit(b"{\"text\":\"quote\\\" slash\\\\ newline\\n\",\"truthy\":true,\"falsey\":false}\0"),
            b"{\"falsey\":false,\"text\":\"quote\\\" slash\\\\ newline\\n\",\"truthy\":true}"
        );
    }

    #[test]
    fn emits_non_utf8_string_bytes_unchanged() {
        assert_eq!(emit(b"{\"raw\":\"\xff\"}\0"), b"{\"raw\":\"\xff\"}");
    }

    #[test]
    fn emits_i64_extremes() {
        assert_eq!(
            emit(b"{\"min\":-9223372036854775808,\"max\":9223372036854775807}\0"),
            b"{\"max\":9223372036854775807,\"min\":-9223372036854775808}"
        );
    }

    #[test]
    fn emits_sorted_objects_and_insertion_ordered_arrays() {
        assert_eq!(
            emit(b"{\"z\":0,\"items\":[{\"z\":1,\"a\":2},{\"b\":3},{\"a\":4}],\"a\":9}\0"),
            b"{\"a\":9,\"items\":[{\"a\":2,\"z\":1},{\"b\":3},{\"a\":4}],\"z\":0}"
        );
    }

    #[test]
    fn null_node_has_no_output() {
        unsafe {
            assert!(json_to_string(::core::ptr::null_mut()).is_null());
        }
    }
}
