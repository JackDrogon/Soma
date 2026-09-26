//! OSC 8 hyperlinks (tmux `hyperlinks.c`).
//!
//! Each URI and internal ID pair gets a [`LinkId`] within its screen's
//! registry; that number is what grid cells and styles carry. A link also has
//! the internal ID the application inside sent, and an external ID that tmux
//! sends to the outer terminal instead. Anonymous links (no internal ID) are
//! never shared, even for the same URI: terminals should not tie them together.

use crate::platform::libc_bindings::{VIS_CSTYLE, VIS_OCTAL, free};
use crate::terminal::utf8::utf8_stravis;
use std::collections::BTreeMap;
use std::ffi::{CStr, CString, c_char};
use std::marker::PhantomData;
use std::num::{NonZeroU32, TryFromIntError};

/// Adding the link that brings the total, across every registry, to this many
/// evicts the oldest one.
const MAX_HYPERLINKS: usize = 5000;
/// URIs longer than this once escaped get no link.
const MAX_HYPERLINK_URI: usize = 1024;

/// A hyperlink's number within its registry (tmux's "inner"), as cells and
/// styles carry it. Packed grid entries store it as a `u32` where 0 means no
/// link, which is why it is non-zero.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LinkId(NonZeroU32);

impl LinkId {
    const FIRST: Self = Self(NonZeroU32::MIN);

    /// The number after this one. tmux's counter wraps through 0, which no cell
    /// can carry; skipping it cannot collide, because the global limit evicts
    /// every link long before 2^32 newer ones exist.
    fn next(self) -> Self {
        Self(
            self.0
                .checked_add(1)
                .unwrap_or(NonZeroU32::MIN),
        )
    }
}

impl From<LinkId> for u32 {
    #[inline]
    fn from(link: LinkId) -> u32 {
        link.0
            .get()
    }
}

impl TryFrom<u32> for LinkId {
    type Error = TryFromIntError;

    /// Fails for 0, packed storage's "no link".
    #[inline]
    fn try_from(raw: u32) -> Result<Self, Self::Error> {
        NonZeroU32::try_from(raw).map(Self)
    }
}

/// One stored hyperlink. Its strings are escaped as tmux stores them and stay
/// NUL-terminated because they go straight to `%s` and terminfo sinks.
pub struct Hyperlink {
    uri: CString,
    /// Empty for an anonymous link.
    internal_id: CString,
    /// `tmux<hex>`: the ID the outer terminal sees.
    external_id: CString,
    /// This link's key in [`HyperlinkStore::by_age`].
    age: u64,
}

impl Hyperlink {
    pub fn uri(&self) -> &CStr {
        &self.uri
    }

    /// Empty for an anonymous link.
    pub fn internal_id(&self) -> &CStr {
        &self.internal_id
    }

    pub fn external_id(&self) -> &CStr {
        &self.external_id
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct RegistryId(u64);

/// The links the screens sharing one [`Hyperlinks`] handle see.
struct Registry {
    /// Handles to this registry still alive (tmux's `references`).
    references: u32,
    next_link: LinkId,
    links: BTreeMap<LinkId, Hyperlink>,
    /// Links with an internal ID by (internal ID, URI): that pair always gets
    /// the same link.
    named: BTreeMap<(CString, CString), LinkId>,
}

const LIVE_REGISTRY: &str = "a live Hyperlinks handle has a registry";

/// Every registry's links. They live together because the limit and the
/// eviction order are process-wide (tmux's `global_hyperlinks`): adding a link
/// to one registry can evict one from another.
struct HyperlinkStore {
    registries: BTreeMap<RegistryId, Registry>,
    /// Every stored link, oldest first.
    by_age: BTreeMap<u64, (RegistryId, LinkId)>,
    next_registry: u64,
    next_age: u64,
    /// Never reused, so the outer terminal cannot confuse two links.
    next_external_id: u64,
}

impl HyperlinkStore {
    const fn new() -> Self {
        Self {
            registries: BTreeMap::new(),
            by_age: BTreeMap::new(),
            next_registry: 0,
            next_age: 0,
            next_external_id: 1,
        }
    }

    fn create_registry(&mut self) -> RegistryId {
        let registry = RegistryId(self.next_registry);
        self.next_registry += 1;
        self.registries
            .insert(
                registry,
                Registry {
                    references: 1,
                    next_link: LinkId::FIRST,
                    links: BTreeMap::new(),
                    named: BTreeMap::new(),
                },
            );
        registry
    }

    fn share(&mut self, registry: RegistryId) {
        self.registries
            .get_mut(&registry)
            .expect(LIVE_REGISTRY)
            .references += 1;
    }

    /// Drops one reference; the last one takes the registry and its links with
    /// it. Returns whether that happened.
    fn release(&mut self, registry: RegistryId) -> bool {
        let entry = self
            .registries
            .get_mut(&registry)
            .expect(LIVE_REGISTRY);
        entry.references -= 1;
        if entry.references > 0 {
            return false;
        }
        self.reset(registry);
        self.registries
            .remove(&registry);
        true
    }

    /// Forgets every link of a registry. Its numbering carries on, as in tmux.
    fn reset(&mut self, registry: RegistryId) {
        let entry = self
            .registries
            .get_mut(&registry)
            .expect(LIVE_REGISTRY);
        entry
            .named
            .clear();
        for link in std::mem::take(&mut entry.links).into_values() {
            self.by_age
                .remove(&link.age);
        }
    }

    /// Stores a link, or finds the one the same internal ID and URI already
    /// have. `None` when the escaped URI is too long.
    fn put(&mut self, registry: RegistryId, uri: &CStr, internal_id: Option<&CStr>) -> Option<LinkId> {
        // Step 1: escape both strings, rejecting a URI too long to keep.
        let uri = escaped(uri);
        if uri
            .as_bytes()
            .len()
            > MAX_HYPERLINK_URI
        {
            return None;
        }
        let internal_id = escaped(internal_id.unwrap_or_default());

        // Step 2: a named pair already stored is shared.
        let entry = self
            .registries
            .get_mut(&registry)
            .expect(LIVE_REGISTRY);
        let key = (internal_id, uri);
        if !key
            .0
            .is_empty()
            && let Some(&link) = entry
                .named
                .get(&key)
        {
            return Some(link);
        }
        let (internal_id, uri) = key;

        // Step 3: store a new link as the newest in the global order.
        let link = entry.next_link;
        entry.next_link = link.next();
        if !internal_id.is_empty() {
            entry
                .named
                .insert((internal_id.clone(), uri.clone()), link);
        }
        let external_id =
            CString::new(format!("tmux{:X}", self.next_external_id)).expect("hex digits have no NUL");
        self.next_external_id += 1;
        let age = self.next_age;
        self.next_age += 1;
        entry
            .links
            .insert(
                link,
                Hyperlink {
                    uri,
                    internal_id,
                    external_id,
                    age,
                },
            );
        self.by_age
            .insert(age, (registry, link));

        // Step 4: the link that reaches the limit pushes out the oldest.
        if self
            .by_age
            .len()
            == MAX_HYPERLINKS
        {
            self.evict_oldest();
        }
        Some(link)
    }

    fn evict_oldest(&mut self) {
        let Some((_, (registry, link))) = self
            .by_age
            .pop_first()
        else {
            return;
        };
        let entry = self
            .registries
            .get_mut(&registry)
            .expect(LIVE_REGISTRY);
        let evicted = entry
            .links
            .remove(&link)
            .expect("every aged link is stored");
        entry
            .named
            .remove(&(evicted.internal_id, evicted.uri));
    }

    fn get(&self, registry: RegistryId, link: LinkId) -> Option<&Hyperlink> {
        self.registries[&registry]
            .links
            .get(&link)
    }
}

/// `text` escaped (`VIS_OCTAL | VIS_CSTYLE`) as tmux stores link strings.
fn escaped(text: &CStr) -> CString {
    let mut visible: *mut c_char = std::ptr::null_mut();
    // SAFETY: `text` is NUL-terminated; utf8_stravis always sets `visible` to a
    // fresh malloc'd NUL-terminated string, which is freed once copied.
    unsafe {
        utf8_stravis(&mut visible, text.as_ptr(), VIS_OCTAL | VIS_CSTYLE);
        let owned = CStr::from_ptr(visible).to_owned();
        free(visible.cast());
        owned
    }
}

/// The one store, as tmux's globals were. Mutable process-global state, so it
/// stays a `static mut` reached only through [`store`] until the server state
/// takes over the globals (plan B10, M8).
static mut HYPERLINK_STORE: HyperlinkStore = HyperlinkStore::new();

/// # Safety
/// Server thread only, and the borrow must end before the store is reached again.
unsafe fn store() -> &'static mut HyperlinkStore {
    unsafe { &mut *(&raw mut HYPERLINK_STORE) }
}

/// One reference to a hyperlink registry (tmux's `struct hyperlinks`).
///
/// Cloning shares the registry (a copy-mode or popup screen shows the base
/// screen's cells, so it must resolve their links) and dropping releases one
/// reference; the last one takes the registry's links with it.
///
/// Not `Send`: the store behind every handle is reached without locking, so a
/// handle, made on the server thread by [`Hyperlinks::new`], stays there.
pub struct Hyperlinks {
    registry: RegistryId,
    server_thread_only: PhantomData<*const ()>,
}

impl Hyperlinks {
    /// A new, empty registry.
    ///
    /// # Safety
    /// Server thread only.
    #[must_use]
    pub unsafe fn new() -> Self {
        let registry = unsafe { store() }.create_registry();
        Self {
            registry,
            server_thread_only: PhantomData,
        }
    }

    /// Forgets every link but keeps the registry.
    pub fn reset(&self) {
        // SAFETY: handles never leave the server thread, and the store borrow
        // ends before this returns.
        unsafe { store() }.reset(self.registry);
    }
}

impl Clone for Hyperlinks {
    fn clone(&self) -> Self {
        // SAFETY: as in `reset`.
        unsafe { store() }.share(self.registry);
        Self {
            registry: self.registry,
            server_thread_only: PhantomData,
        }
    }
}

impl Drop for Hyperlinks {
    fn drop(&mut self) {
        // SAFETY: as in `reset`.
        unsafe { store() }.release(self.registry);
    }
}

/// Stores `uri` under `internal_id` (null for an anonymous link), or finds the
/// link the same pair already has. `None` when the URI is too long.
///
/// # Safety
/// `hl` points to a live handle; `uri` and a non-null `internal_id` are NUL-terminated.
pub unsafe fn hyperlinks_put(
    hl: *mut Hyperlinks,
    uri: *const c_char,
    internal_id: *const c_char,
) -> Option<LinkId> {
    unsafe {
        let internal_id = (!internal_id.is_null()).then(|| CStr::from_ptr(internal_id));
        store().put((*hl).registry, CStr::from_ptr(uri), internal_id)
    }
}

/// The link `link` names in `hl`, if it is still stored.
///
/// # Safety
/// `hl` points to a live handle; the result is not used after the next put,
/// reset or release on any registry, since those can evict it.
pub unsafe fn hyperlinks_get<'a>(hl: *mut Hyperlinks, link: LinkId) -> Option<&'a Hyperlink> {
    unsafe { store().get((*hl).registry, link) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(raw: u32) -> LinkId {
        LinkId::try_from(raw).unwrap()
    }

    fn store_with_registry() -> (HyperlinkStore, RegistryId) {
        let mut store = HyperlinkStore::new();
        let registry = store.create_registry();
        (store, registry)
    }

    #[test]
    fn a_stored_link_reads_back_escaped() {
        let (mut store, registry) = store_with_registry();
        let stored = store.put(registry, c"https://example.invalid/\x01", Some(c"id"));
        assert_eq!(stored, Some(link(1)));

        let hyperlink = store
            .get(registry, link(1))
            .expect("the link is stored");
        assert_eq!(hyperlink.uri(), c"https://example.invalid/\\001");
        assert_eq!(hyperlink.internal_id(), c"id");
        assert_eq!(hyperlink.external_id(), c"tmux1");
        assert!(
            store
                .get(registry, link(2))
                .is_none()
        );
    }

    #[test]
    fn the_same_named_pair_shares_one_link() {
        let (mut store, registry) = store_with_registry();
        let first = store.put(registry, c"https://a.invalid/", Some(c"id"));
        assert_eq!(store.put(registry, c"https://a.invalid/", Some(c"id")), first);

        // A different URI or ID is a different link, and a new external ID:
        // the shared lookup consumed none.
        let other_uri = store
            .put(registry, c"https://b.invalid/", Some(c"id"))
            .unwrap();
        let other_id = store
            .put(registry, c"https://a.invalid/", Some(c"id2"))
            .unwrap();
        assert_eq!((first, other_uri, other_id), (Some(link(1)), link(2), link(3)));
        assert_eq!(
            store
                .get(registry, other_id)
                .unwrap()
                .external_id(),
            c"tmux3"
        );
    }

    #[test]
    fn anonymous_links_are_never_shared() {
        let (mut store, registry) = store_with_registry();
        let links = [
            store.put(registry, c"https://a.invalid/", None),
            store.put(registry, c"https://a.invalid/", None),
            store.put(registry, c"https://a.invalid/", Some(c"")),
        ];
        assert_eq!(links, [Some(link(1)), Some(link(2)), Some(link(3))]);
        assert_eq!(
            store
                .get(registry, link(3))
                .unwrap()
                .internal_id(),
            c""
        );
    }

    #[test]
    fn a_uri_too_long_once_escaped_gets_no_link() {
        let (mut store, registry) = store_with_registry();
        let longest = CString::new(vec![b'a'; MAX_HYPERLINK_URI]).unwrap();
        // Escaping turns the byte into four, pushing the URI over the limit.
        let too_long = CString::new([&[b'a'; MAX_HYPERLINK_URI - 3][..], b"\x01".as_slice()].concat()).unwrap();

        assert_eq!(store.put(registry, &too_long, None), None);
        assert_eq!(store.put(registry, &longest, None), Some(link(1)));
        // The rejected URI took neither a number nor an external ID.
        assert_eq!(
            store
                .get(registry, link(1))
                .unwrap()
                .external_id(),
            c"tmux1"
        );
    }

    #[test]
    fn reaching_the_limit_evicts_the_oldest_link_of_any_registry() {
        let mut store = HyperlinkStore::new();
        let first = store.create_registry();
        let second = store.create_registry();
        assert_eq!(store.put(first, c"https://oldest.invalid/", Some(c"id")), Some(link(1)));
        for _ in 1..MAX_HYPERLINKS - 1 {
            store
                .put(second, c"https://other.invalid/", None)
                .unwrap();
        }
        assert_eq!(
            store
                .by_age
                .len(),
            MAX_HYPERLINKS - 1
        );
        assert!(
            store
                .get(first, link(1))
                .is_some(),
            "evicted below the limit"
        );

        // The link that reaches the limit is kept; the oldest, in another
        // registry, goes, and its pair is no longer shared.
        let newest = store
            .put(second, c"https://newest.invalid/", None)
            .unwrap();
        assert_eq!(
            store
                .by_age
                .len(),
            MAX_HYPERLINKS - 1
        );
        assert!(
            store
                .get(first, link(1))
                .is_none()
        );
        assert!(
            store
                .get(second, link(1))
                .is_some(),
            "only the oldest goes"
        );
        assert!(
            store
                .get(second, newest)
                .is_some()
        );
        assert_eq!(store.put(first, c"https://oldest.invalid/", Some(c"id")), Some(link(2)));

        // That put reached the limit again, so the next oldest went.
        assert!(
            store
                .get(second, link(1))
                .is_none()
        );
        assert!(
            store
                .get(second, link(2))
                .is_some()
        );
    }

    #[test]
    fn reset_forgets_links_but_keeps_numbering() {
        let mut store = HyperlinkStore::new();
        let reset = store.create_registry();
        let kept = store.create_registry();
        store
            .put(reset, c"https://a.invalid/", Some(c"id"))
            .unwrap();
        store
            .put(kept, c"https://a.invalid/", Some(c"id"))
            .unwrap();

        store.reset(reset);
        assert!(
            store
                .get(reset, link(1))
                .is_none()
        );
        assert!(
            store
                .get(kept, link(1))
                .is_some()
        );
        assert_eq!(
            store
                .by_age
                .len(),
            1
        );
        // The pair is forgotten too, and numbering carries on as in tmux.
        assert_eq!(store.put(reset, c"https://a.invalid/", Some(c"id")), Some(link(2)));
    }

    #[test]
    fn a_shared_registry_lives_until_its_last_release() {
        let (mut store, registry) = store_with_registry();
        store.share(registry);
        store
            .put(registry, c"https://a.invalid/", None)
            .unwrap();

        assert!(!store.release(registry));
        assert!(
            store
                .get(registry, link(1))
                .is_some()
        );
        assert!(store.release(registry));
        assert!(
            store
                .registries
                .is_empty()
        );
        assert!(
            store
                .by_age
                .is_empty()
        );
    }

    #[test]
    fn packed_storage_zero_is_no_link() {
        assert!(LinkId::try_from(0).is_err());
        assert_eq!(u32::from(link(7)), 7);
        assert_eq!(link(u32::MAX).next(), LinkId::FIRST);
    }
}
