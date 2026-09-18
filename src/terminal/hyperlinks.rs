use crate::src::platform::libc_bindings::{free, strcmp, strlen};
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::ops::Bound;

unsafe extern "C" {
    unsafe fn xcalloc(_: size_t, _: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xasprintf(
        _: *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    unsafe fn utf8_stravis(
        _: *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_int,
    ) -> size_t;
}
pub use crate::src::platform::libc_bindings::{__u_int, size_t, u_int};
#[derive(Copy, Clone)]
#[repr(C)]
pub struct hyperlinks {
    pub next_inner: u_int,
    pub by_inner: hyperlinks_by_inner_tree,
    pub by_uri: hyperlinks_by_uri_tree,
    pub references: u_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct hyperlinks_by_uri_tree {
    pub rbh_root: *mut hyperlinks_uri,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct hyperlinks_uri {
    pub tree: *mut hyperlinks,
    pub inner: u_int,
    pub internal_id: *const ::core::ffi::c_char,
    pub external_id: *const ::core::ffi::c_char,
    pub uri: *const ::core::ffi::c_char,
    pub list_entry: C2Rust_Unnamed_1,
    pub by_inner_entry: C2Rust_Unnamed_0,
    pub by_uri_entry: C2Rust_Unnamed,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed {
    pub rbe_left: *mut hyperlinks_uri,
    pub rbe_right: *mut hyperlinks_uri,
    pub rbe_parent: *mut hyperlinks_uri,
    pub rbe_color: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_0 {
    pub rbe_left: *mut hyperlinks_uri,
    pub rbe_right: *mut hyperlinks_uri,
    pub rbe_parent: *mut hyperlinks_uri,
    pub rbe_color: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_1 {
    pub tqe_next: *mut hyperlinks_uri,
    pub tqe_prev: *mut *mut hyperlinks_uri,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct hyperlinks_by_inner_tree {
    pub rbh_root: *mut hyperlinks_uri,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct hyperlinks_list {
    pub tqh_first: *mut hyperlinks_uri,
    pub tqh_last: *mut *mut hyperlinks_uri,
}
pub use crate::src::platform::libc_bindings::NULL;
pub const RB_BLACK: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const RB_RED: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const RB_NEGINF: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
pub use crate::src::platform::libc_bindings::{VIS_CSTYLE, VIS_OCTAL};
pub const MAX_HYPERLINKS: ::core::ffi::c_int = 5000 as ::core::ffi::c_int;
pub const MAX_HYPERLINK_URI: ::core::ffi::c_int = 1024 as ::core::ffi::c_int;
static mut hyperlinks_next_external_id: ::core::ffi::c_longlong = 1
    as ::core::ffi::c_longlong;
static mut global_hyperlinks_count: u_int = 0;
static mut global_hyperlinks: hyperlinks_list = hyperlinks_list {
    tqh_first: ::core::ptr::null_mut::<hyperlinks_uri>(),
    tqh_last: ::core::ptr::null_mut::<*mut hyperlinks_uri>(),
};

#[derive(Clone, Copy)]
struct HyperlinkUriKey {
    internal_id: *const ::core::ffi::c_char,
    uri: *const ::core::ffi::c_char,
    inner: u_int,
}
impl PartialEq for HyperlinkUriKey {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for HyperlinkUriKey {}
impl Ord for HyperlinkUriKey {
    fn cmp(&self, other: &Self) -> Ordering {
        unsafe {
            let left_empty = *self.internal_id == 0;
            let right_empty = *other.internal_id == 0;
            if left_empty || right_empty {
                if !left_empty {
                    return Ordering::Less;
                }
                if !right_empty {
                    return Ordering::Greater;
                }
                return self.inner.cmp(&other.inner);
            }
            match strcmp(self.internal_id, other.internal_id).cmp(&0) {
                Ordering::Equal => strcmp(self.uri, other.uri).cmp(&0),
                ord => ord,
            }
        }
    }
}
impl PartialOrd for HyperlinkUriKey {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

unsafe fn hyperlink_uri_key(elm: *mut hyperlinks_uri) -> HyperlinkUriKey {
    HyperlinkUriKey {
        internal_id: (*elm).internal_id,
        uri: (*elm).uri,
        inner: (*elm).inner,
    }
}

static mut HYPERLINK_URI_TREES: BTreeMap<usize, BTreeMap<HyperlinkUriKey, *mut hyperlinks_uri>> =
    BTreeMap::new();
static mut HYPERLINK_URI_OWNER: BTreeMap<usize, usize> = BTreeMap::new();
static mut HYPERLINK_INNER_TREES: BTreeMap<usize, BTreeMap<u_int, *mut hyperlinks_uri>> =
    BTreeMap::new();
static mut HYPERLINK_INNER_OWNER: BTreeMap<usize, usize> = BTreeMap::new();

unsafe extern "C" fn hyperlinks_by_uri_tree_RB_FIND(
    mut head: *mut hyperlinks_by_uri_tree,
    mut elm: *mut hyperlinks_uri,
) -> *mut hyperlinks_uri {
    return (*(&raw mut HYPERLINK_URI_TREES))
        .get(&(head as usize))
        .and_then(|tree| tree.get(&hyperlink_uri_key(elm)))
        .copied()
        .unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn hyperlinks_by_uri_tree_RB_REMOVE(
    mut head: *mut hyperlinks_by_uri_tree,
    mut elm: *mut hyperlinks_uri,
) -> *mut hyperlinks_uri {
    (*(&raw mut HYPERLINK_URI_OWNER)).remove(&(elm as usize));
    let trees = &raw mut HYPERLINK_URI_TREES;
    let empty = if let Some(tree) = (*trees).get_mut(&(head as usize)) {
        tree.remove(&hyperlink_uri_key(elm));
        tree.is_empty()
    } else {
        false
    };
    if empty {
        (*trees).remove(&(head as usize));
    }
    return elm;
}
unsafe extern "C" fn hyperlinks_by_uri_tree_RB_INSERT(
    mut head: *mut hyperlinks_by_uri_tree,
    mut elm: *mut hyperlinks_uri,
) -> *mut hyperlinks_uri {
    let tree = (*(&raw mut HYPERLINK_URI_TREES))
        .entry(head as usize)
        .or_default();
    match tree.entry(hyperlink_uri_key(elm)) {
        std::collections::btree_map::Entry::Occupied(occupied) => return *occupied.get(),
        std::collections::btree_map::Entry::Vacant(vacant) => {
            vacant.insert(elm);
        }
    }
    (*(&raw mut HYPERLINK_URI_OWNER)).insert(elm as usize, head as usize);
    let _ = head;
    return ::core::ptr::null_mut::<hyperlinks_uri>();
}
unsafe extern "C" fn hyperlinks_by_inner_tree_RB_REMOVE(
    mut head: *mut hyperlinks_by_inner_tree,
    mut elm: *mut hyperlinks_uri,
) -> *mut hyperlinks_uri {
    (*(&raw mut HYPERLINK_INNER_OWNER)).remove(&(elm as usize));
    let trees = &raw mut HYPERLINK_INNER_TREES;
    let empty = if let Some(tree) = (*trees).get_mut(&(head as usize)) {
        tree.remove(&(*elm).inner);
        tree.is_empty()
    } else {
        false
    };
    if empty {
        (*trees).remove(&(head as usize));
    }
    return elm;
}
unsafe extern "C" fn hyperlinks_by_inner_tree_RB_INSERT(
    mut head: *mut hyperlinks_by_inner_tree,
    mut elm: *mut hyperlinks_uri,
) -> *mut hyperlinks_uri {
    let tree = (*(&raw mut HYPERLINK_INNER_TREES))
        .entry(head as usize)
        .or_default();
    match tree.entry((*elm).inner) {
        std::collections::btree_map::Entry::Occupied(occupied) => return *occupied.get(),
        std::collections::btree_map::Entry::Vacant(vacant) => {
            vacant.insert(elm);
        }
    }
    (*(&raw mut HYPERLINK_INNER_OWNER)).insert(elm as usize, head as usize);
    let _ = head;
    return ::core::ptr::null_mut::<hyperlinks_uri>();
}
unsafe extern "C" fn hyperlinks_by_inner_tree_RB_FIND(
    mut head: *mut hyperlinks_by_inner_tree,
    mut elm: *mut hyperlinks_uri,
) -> *mut hyperlinks_uri {
    return (*(&raw mut HYPERLINK_INNER_TREES))
        .get(&(head as usize))
        .and_then(|tree| tree.get(&(*elm).inner))
        .copied()
        .unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn hyperlinks_by_inner_tree_RB_NEXT(
    mut elm: *mut hyperlinks_uri,
) -> *mut hyperlinks_uri {
    let Some(head) = (*(&raw mut HYPERLINK_INNER_OWNER)).get(&(elm as usize)).copied() else {
        return ::core::ptr::null_mut();
    };
    let Some(tree) = (*(&raw mut HYPERLINK_INNER_TREES)).get(&head) else {
        return ::core::ptr::null_mut();
    };
    return tree
        .range((Bound::Excluded((*elm).inner), Bound::Unbounded))
        .next()
        .map(|(_, ptr)| *ptr)
        .unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn hyperlinks_by_inner_tree_RB_MINMAX(
    mut head: *mut hyperlinks_by_inner_tree,
    mut val: ::core::ffi::c_int,
) -> *mut hyperlinks_uri {
    let Some(tree) = (*(&raw mut HYPERLINK_INNER_TREES)).get(&(head as usize)) else {
        return ::core::ptr::null_mut();
    };
    let ptr = if val < 0 as ::core::ffi::c_int {
        tree.values().next()
    } else {
        tree.values().next_back()
    };
    return ptr.copied().unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn hyperlinks_remove(mut hlu: *mut hyperlinks_uri) {
    let mut hl: *mut hyperlinks = (*hlu).tree;
    if !(*hlu).list_entry.tqe_next.is_null() {
        (*(*hlu).list_entry.tqe_next).list_entry.tqe_prev = (*hlu).list_entry.tqe_prev;
    } else {
        global_hyperlinks.tqh_last = (*hlu).list_entry.tqe_prev;
    }
    *(*hlu).list_entry.tqe_prev = (*hlu).list_entry.tqe_next;
    global_hyperlinks_count = global_hyperlinks_count.wrapping_sub(1);
    hyperlinks_by_inner_tree_RB_REMOVE(&raw mut (*hl).by_inner, hlu);
    hyperlinks_by_uri_tree_RB_REMOVE(&raw mut (*hl).by_uri, hlu);
    free((*hlu).internal_id as *mut ::core::ffi::c_void);
    free((*hlu).external_id as *mut ::core::ffi::c_void);
    free((*hlu).uri as *mut ::core::ffi::c_void);
    free(hlu as *mut ::core::ffi::c_void);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hyperlinks_put(
    mut hl: *mut hyperlinks,
    mut uri_in: *const ::core::ffi::c_char,
    mut internal_id_in: *const ::core::ffi::c_char,
) -> u_int {
    let mut find: hyperlinks_uri = hyperlinks_uri {
        tree: ::core::ptr::null_mut::<hyperlinks>(),
        inner: 0,
        internal_id: ::core::ptr::null::<::core::ffi::c_char>(),
        external_id: ::core::ptr::null::<::core::ffi::c_char>(),
        uri: ::core::ptr::null::<::core::ffi::c_char>(),
        list_entry: C2Rust_Unnamed_1 {
            tqe_next: ::core::ptr::null_mut::<hyperlinks_uri>(),
            tqe_prev: ::core::ptr::null_mut::<*mut hyperlinks_uri>(),
        },
        by_inner_entry: C2Rust_Unnamed_0 {
            rbe_left: ::core::ptr::null_mut::<hyperlinks_uri>(),
            rbe_right: ::core::ptr::null_mut::<hyperlinks_uri>(),
            rbe_parent: ::core::ptr::null_mut::<hyperlinks_uri>(),
            rbe_color: 0,
        },
        by_uri_entry: C2Rust_Unnamed {
            rbe_left: ::core::ptr::null_mut::<hyperlinks_uri>(),
            rbe_right: ::core::ptr::null_mut::<hyperlinks_uri>(),
            rbe_parent: ::core::ptr::null_mut::<hyperlinks_uri>(),
            rbe_color: 0,
        },
    };
    let mut hlu: *mut hyperlinks_uri = ::core::ptr::null_mut::<hyperlinks_uri>();
    let mut uri: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut internal_id: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut external_id: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    if internal_id_in.is_null() {
        internal_id_in = b"\0".as_ptr() as *const ::core::ffi::c_char;
    }
    utf8_stravis(&raw mut uri, uri_in, VIS_OCTAL | VIS_CSTYLE);
    if strlen(uri) > MAX_HYPERLINK_URI as size_t {
        free(uri as *mut ::core::ffi::c_void);
        return 0 as u_int;
    }
    utf8_stravis(&raw mut internal_id, internal_id_in, VIS_OCTAL | VIS_CSTYLE);
    if *internal_id as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        find.uri = uri;
        find.internal_id = internal_id;
        hlu = hyperlinks_by_uri_tree_RB_FIND(&raw mut (*hl).by_uri, &raw mut find);
        if !hlu.is_null() {
            free(uri as *mut ::core::ffi::c_void);
            free(internal_id as *mut ::core::ffi::c_void);
            return (*hlu).inner;
        }
    }
    let c2rust_fresh0 = hyperlinks_next_external_id;
    hyperlinks_next_external_id += 1;
    xasprintf(
        &raw mut external_id,
        b"tmux%llX\0".as_ptr() as *const ::core::ffi::c_char,
        c2rust_fresh0,
    );
    hlu = xcalloc(1 as size_t, ::core::mem::size_of::<hyperlinks_uri>())
        as *mut hyperlinks_uri;
    let c2rust_fresh1 = (*hl).next_inner;
    (*hl).next_inner = (*hl).next_inner.wrapping_add(1);
    (*hlu).inner = c2rust_fresh1;
    (*hlu).internal_id = internal_id;
    (*hlu).external_id = external_id;
    (*hlu).uri = uri;
    (*hlu).tree = hl as *mut hyperlinks;
    hyperlinks_by_uri_tree_RB_INSERT(&raw mut (*hl).by_uri, hlu);
    hyperlinks_by_inner_tree_RB_INSERT(&raw mut (*hl).by_inner, hlu);
    (*hlu).list_entry.tqe_next = ::core::ptr::null_mut::<hyperlinks_uri>();
    (*hlu).list_entry.tqe_prev = global_hyperlinks.tqh_last;
    *global_hyperlinks.tqh_last = hlu;
    global_hyperlinks.tqh_last = &raw mut (*hlu).list_entry.tqe_next;
    global_hyperlinks_count = global_hyperlinks_count.wrapping_add(1);
    if global_hyperlinks_count == MAX_HYPERLINKS as u_int {
        hyperlinks_remove(global_hyperlinks.tqh_first);
    }
    return (*hlu).inner;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hyperlinks_get(
    mut hl: *mut hyperlinks,
    mut inner: u_int,
    mut uri_out: *mut *const ::core::ffi::c_char,
    mut internal_id_out: *mut *const ::core::ffi::c_char,
    mut external_id_out: *mut *const ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut find: hyperlinks_uri = hyperlinks_uri {
        tree: ::core::ptr::null_mut::<hyperlinks>(),
        inner: 0,
        internal_id: ::core::ptr::null::<::core::ffi::c_char>(),
        external_id: ::core::ptr::null::<::core::ffi::c_char>(),
        uri: ::core::ptr::null::<::core::ffi::c_char>(),
        list_entry: C2Rust_Unnamed_1 {
            tqe_next: ::core::ptr::null_mut::<hyperlinks_uri>(),
            tqe_prev: ::core::ptr::null_mut::<*mut hyperlinks_uri>(),
        },
        by_inner_entry: C2Rust_Unnamed_0 {
            rbe_left: ::core::ptr::null_mut::<hyperlinks_uri>(),
            rbe_right: ::core::ptr::null_mut::<hyperlinks_uri>(),
            rbe_parent: ::core::ptr::null_mut::<hyperlinks_uri>(),
            rbe_color: 0,
        },
        by_uri_entry: C2Rust_Unnamed {
            rbe_left: ::core::ptr::null_mut::<hyperlinks_uri>(),
            rbe_right: ::core::ptr::null_mut::<hyperlinks_uri>(),
            rbe_parent: ::core::ptr::null_mut::<hyperlinks_uri>(),
            rbe_color: 0,
        },
    };
    let mut hlu: *mut hyperlinks_uri = ::core::ptr::null_mut::<hyperlinks_uri>();
    find.inner = inner;
    hlu = hyperlinks_by_inner_tree_RB_FIND(&raw mut (*hl).by_inner, &raw mut find);
    if hlu.is_null() {
        return 0 as ::core::ffi::c_int;
    }
    if !internal_id_out.is_null() {
        *internal_id_out = (*hlu).internal_id;
    }
    if !external_id_out.is_null() {
        *external_id_out = (*hlu).external_id;
    }
    *uri_out = (*hlu).uri;
    return 1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hyperlinks_init() -> *mut hyperlinks {
    let mut hl: *mut hyperlinks = ::core::ptr::null_mut::<hyperlinks>();
    hl = xcalloc(1 as size_t, ::core::mem::size_of::<hyperlinks>()) as *mut hyperlinks;
    (*hl).next_inner = 1 as u_int;
    (*hl).by_uri.rbh_root = ::core::ptr::null_mut::<hyperlinks_uri>();
    (*hl).by_inner.rbh_root = ::core::ptr::null_mut::<hyperlinks_uri>();
    (*hl).references = 1 as u_int;
    return hl;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hyperlinks_copy(mut hl: *mut hyperlinks) -> *mut hyperlinks {
    (*hl).references = (*hl).references.wrapping_add(1);
    return hl;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hyperlinks_reset(mut hl: *mut hyperlinks) {
    let mut hlu: *mut hyperlinks_uri = ::core::ptr::null_mut::<hyperlinks_uri>();
    let mut hlu1: *mut hyperlinks_uri = ::core::ptr::null_mut::<hyperlinks_uri>();
    hlu = hyperlinks_by_inner_tree_RB_MINMAX(&raw mut (*hl).by_inner, RB_NEGINF);
    while !hlu.is_null()
        && {
            hlu1 = hyperlinks_by_inner_tree_RB_NEXT(hlu);
            1 as ::core::ffi::c_int != 0
        }
    {
        hyperlinks_remove(hlu);
        hlu = hlu1;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hyperlinks_free(mut hl: *mut hyperlinks) {
    (*hl).references = (*hl).references.wrapping_sub(1);
    if (*hl).references == 0 as u_int {
        hyperlinks_reset(hl);
        free(hl as *mut ::core::ffi::c_void);
    }
}
unsafe extern "C" fn c2rust_run_static_initializers() {
    global_hyperlinks = hyperlinks_list {
        tqh_first: ::core::ptr::null_mut::<hyperlinks_uri>(),
        tqh_last: &raw mut global_hyperlinks.tqh_first,
    };
}
#[used]
#[cfg_attr(target_os = "linux", unsafe(link_section = ".init_array"))]
#[cfg_attr(target_os = "windows", unsafe(link_section = ".CRT$XIB"))]
#[cfg_attr(target_os = "macos", unsafe(link_section = "__DATA,__mod_init_func"))]
static INIT_ARRAY: [unsafe extern "C" fn(); 1] = [c2rust_run_static_initializers];
