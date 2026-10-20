//! OSC 8 hyperlinks (tmux `hyperlinks.c`).
//!
//! Each URI and internal ID pair gets a [`LinkId`] within its screen's
//! registry; that number is what grid cells and styles carry. A link also has
//! the internal ID the application inside sent, and an external ID that tmux
//! sends to the outer terminal instead. Anonymous links (no internal ID) are
//! never shared, even for the same URI: terminals should not tie them together.

use crate::kernel::link::LinkId;
use crate::kernel::style::StyleLinkSnapshot;
use crate::platform::bytes::c_string_bytes;
use crate::platform::text_diagnostics::WidthTableExt;
use crate::text::vis::VisFlags;
use crate::text::width::WidthTable;
use bstr::BString;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

/// Adding the link that brings the total, across every registry, to this many
/// evicts the oldest one.
const MAX_HYPERLINKS: usize = 5000;
/// URIs longer than this once escaped get no link.
const MAX_HYPERLINK_URI: usize = 1024;

/// One stored hyperlink. Its strings are escaped as tmux stores them.
pub struct Hyperlink {
    uri: BString,
    /// Empty for an anonymous link.
    internal_id: BString,
    /// `tmux<hex>`: the ID the outer terminal sees.
    external_id: BString,
    /// This link's key in [`HyperlinkStore::by_age`].
    age: u64,
}

impl Hyperlink {
    /// Escaped URI bytes sent to the outer terminal; borrowed for this stored link's lifetime.
    pub fn uri(&self) -> &[u8] {
        self.uri
            .as_slice()
    }

    /// Empty for an anonymous link.
    pub fn internal_id(&self) -> &[u8] {
        self.internal_id
            .as_slice()
    }

    /// Store-unique `tmux<hex>` ID bytes, replacing the application's internal ID on output.
    pub fn external_id(&self) -> &[u8] {
        self.external_id
            .as_slice()
    }
}

impl StyleLinkSnapshot for Hyperlink {
    fn uri(&self) -> &[u8] {
        Hyperlink::uri(self)
    }
}

/// Store-local identity of a screen hyperlink registry; distinct from the IDs carried by cells.
/// The store allocates it monotonically so a released registry is not confused with a new one.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct RegistryId(u64);

/// The links the screens sharing one [`Hyperlinks`] handle see.
struct Registry {
    /// Handles to this registry still alive (tmux's `references`).
    references: u32,
    next_link: LinkId,
    links: BTreeMap<LinkId, Rc<Hyperlink>>,
    /// Links with an internal ID by (internal ID, URI): that pair always gets
    /// the same link.
    named: BTreeMap<(BString, BString), LinkId>,
}

const LIVE_REGISTRY: &str = "a live Hyperlinks handle has a registry";

/// Every registry's links. They live together because the limit and the
/// eviction order span the role (tmux's `global_hyperlinks`): adding a link to
/// one registry can evict one from another.
pub struct HyperlinkStore {
    widths: Rc<WidthTable>,
    registries: BTreeMap<RegistryId, Registry>,
    /// Every stored link, oldest first.
    by_age: BTreeMap<u64, (RegistryId, LinkId)>,
    next_registry: u64,
    next_age: u64,
    /// Never reused, so the outer terminal cannot confuse two links.
    next_external_id: u64,
}

impl HyperlinkStore {
    /// Creates a role-local empty store, sharing the width policy used to escape link strings.
    /// Registry and age numbering start at zero; external terminal IDs start at one.
    pub fn new(widths: Rc<WidthTable>) -> Self {
        Self {
            widths,
            registries: BTreeMap::new(),
            by_age: BTreeMap::new(),
            next_registry: 0,
            next_age: 0,
            next_external_id: 1,
        }
    }

    /// Allocates an empty registry with one live handle and its own nonzero cell-ID sequence.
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

    /// Adds a handle reference to an existing live registry; the caller must hold such a handle.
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
    fn put(&mut self, registry: RegistryId, uri: &[u8], internal_id: Option<&[u8]>) -> Option<LinkId> {
        // Step 1: escape both strings, rejecting a URI too long to keep.
        let uri = self.escaped(uri);
        if uri.len() > MAX_HYPERLINK_URI {
            return None;
        }
        let internal_id = self.escaped(internal_id.unwrap_or_default());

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

        // Step 3: store a new link as the newest in the role-wide order.
        let link = entry.next_link;
        entry.next_link = link.next();
        if !internal_id.is_empty() {
            entry
                .named
                .insert((internal_id.clone(), uri.clone()), link);
        }
        let external_id = BString::from(format!("tmux{:X}", self.next_external_id));
        self.next_external_id += 1;
        let age = self.next_age;
        self.next_age += 1;
        entry
            .links
            .insert(
                link,
                Rc::new(Hyperlink {
                    uri,
                    internal_id,
                    external_id,
                    age,
                }),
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

    /// Removes the role's oldest link from its registry and both lookup indexes.
    /// An empty store is unchanged; outstanding `Rc` snapshots may keep the removed link alive.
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
            .remove(&(
                evicted
                    .internal_id
                    .clone(),
                evicted
                    .uri
                    .clone(),
            ));
    }

    /// Shares a link snapshot from a live registry, or returns `None` for an absent or evicted ID.
    fn get(&self, registry: RegistryId, link: LinkId) -> Option<Rc<Hyperlink>> {
        self.registries[&registry]
            .links
            .get(&link)
            .cloned()
    }

    /// `text` escaped (`VIS_OCTAL | VIS_CSTYLE`) as tmux stores link strings.
    fn escaped(&self, text: &[u8]) -> BString {
        self.widths
            .strvis(c_string_bytes(text), VisFlags::OCTAL | VisFlags::CSTYLE)
            .into()
    }
}

/// One reference to a hyperlink registry (tmux's `struct hyperlinks`).
///
/// Cloning shares the registry (a copy-mode or popup screen shows the base
/// screen's cells, so it must resolve their links) and dropping releases one
/// reference; the last one takes the registry's links with it.
///
/// The shared store belongs to one role root. Keeping it in the handle means
/// clone and drop never depend on whichever root is currently installed.
pub struct Hyperlinks {
    store: Rc<RefCell<HyperlinkStore>>,
    registry: RegistryId,
}

impl Hyperlinks {
    /// Creates an empty registry in `store`.
    pub(crate) fn new(store: Rc<RefCell<HyperlinkStore>>) -> Self {
        let registry = store
            .borrow_mut()
            .create_registry();
        Self {
            store,
            registry,
        }
    }

    /// Stores or reuses a named URI pair; anonymous pairs always allocate a new link.
    /// Returns `None` if the escaped URI is too long and may evict the role's oldest link.
    pub fn put(&self, uri: &[u8], internal_id: Option<&[u8]>) -> Option<LinkId> {
        self.store
            .borrow_mut()
            .put(self.registry, uri, internal_id)
    }

    /// Shares this registry's link snapshot, or returns `None` if it was reset or evicted.
    pub fn get(&self, link: LinkId) -> Option<Rc<Hyperlink>> {
        self.store
            .borrow()
            .get(self.registry, link)
    }

    /// Forgets every link but keeps the registry.
    pub fn reset(&self) {
        self.store
            .borrow_mut()
            .reset(self.registry);
    }
}

impl Clone for Hyperlinks {
    /// Adds a reference to the same registry rather than copying its links.
    fn clone(&self) -> Self {
        self.store
            .borrow_mut()
            .share(self.registry);
        Self {
            store: Rc::clone(&self.store),
            registry: self.registry,
        }
    }
}

impl Drop for Hyperlinks {
    fn drop(&mut self) {
        self.store
            .borrow_mut()
            .release(self.registry);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(raw: u32) -> LinkId {
        LinkId::try_from(raw).unwrap()
    }

    fn store_with_registry() -> (HyperlinkStore, RegistryId) {
        let mut store = HyperlinkStore::new(Rc::default());
        let registry = store.create_registry();
        (store, registry)
    }

    #[test]
    fn a_stored_link_reads_back_escaped() {
        let (mut store, registry) = store_with_registry();
        let stored = store.put(registry, b"https://example.invalid/\x01", Some(b"id"));
        assert_eq!(stored, Some(link(1)));

        let hyperlink = store
            .get(registry, link(1))
            .expect("the link is stored");
        assert_eq!(hyperlink.uri(), b"https://example.invalid/\\001");
        assert_eq!(hyperlink.internal_id(), b"id");
        assert_eq!(hyperlink.external_id(), b"tmux1");
        assert!(
            store
                .get(registry, link(2))
                .is_none()
        );
    }

    #[test]
    fn the_same_named_pair_shares_one_link() {
        let (mut store, registry) = store_with_registry();
        let first = store.put(registry, b"https://a.invalid/", Some(b"id"));
        assert_eq!(store.put(registry, b"https://a.invalid/", Some(b"id")), first);

        // A different URI or ID is a different link, and a new external ID:
        // the shared lookup consumed none.
        let other_uri = store
            .put(registry, b"https://b.invalid/", Some(b"id"))
            .unwrap();
        let other_id = store
            .put(registry, b"https://a.invalid/", Some(b"id2"))
            .unwrap();
        assert_eq!((first, other_uri, other_id), (Some(link(1)), link(2), link(3)));
        assert_eq!(
            store
                .get(registry, other_id)
                .unwrap()
                .external_id(),
            b"tmux3"
        );
    }

    #[test]
    fn anonymous_links_are_never_shared() {
        let (mut store, registry) = store_with_registry();
        let links = [
            store.put(registry, b"https://a.invalid/", None),
            store.put(registry, b"https://a.invalid/", None),
            store.put(registry, b"https://a.invalid/", Some(b"")),
        ];
        assert_eq!(links, [Some(link(1)), Some(link(2)), Some(link(3))]);
        assert_eq!(
            store
                .get(registry, link(3))
                .unwrap()
                .internal_id(),
            b""
        );
    }

    #[test]
    fn a_uri_too_long_once_escaped_gets_no_link() {
        let (mut store, registry) = store_with_registry();
        let longest = vec![b'a'; MAX_HYPERLINK_URI];
        // Escaping turns the byte into four, pushing the URI over the limit.
        let too_long = [&[b'a'; MAX_HYPERLINK_URI - 3][..], b"\x01".as_slice()].concat();

        assert_eq!(store.put(registry, &too_long, None), None);
        assert_eq!(store.put(registry, &longest, None), Some(link(1)));
        // The rejected URI took neither a number nor an external ID.
        assert_eq!(
            store
                .get(registry, link(1))
                .unwrap()
                .external_id(),
            b"tmux1"
        );
    }

    #[test]
    fn input_ends_at_the_first_nul() {
        let (mut store, registry) = store_with_registry();
        let stored = store.put(registry, b"https://a.invalid/\0ignored", Some(b"id\0ignored"));
        let hyperlink = store
            .get(registry, stored.unwrap())
            .unwrap();

        assert_eq!(hyperlink.uri(), b"https://a.invalid/");
        assert_eq!(hyperlink.internal_id(), b"id");
    }

    #[test]
    fn reaching_the_limit_evicts_the_oldest_link_of_any_registry() {
        let mut store = HyperlinkStore::new(Rc::default());
        let first = store.create_registry();
        let second = store.create_registry();
        assert_eq!(store.put(first, b"https://oldest.invalid/", Some(b"id")), Some(link(1)));
        for _ in 1..MAX_HYPERLINKS - 1 {
            store
                .put(second, b"https://other.invalid/", None)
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
            .put(second, b"https://newest.invalid/", None)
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
        assert_eq!(store.put(first, b"https://oldest.invalid/", Some(b"id")), Some(link(2)));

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
        let mut store = HyperlinkStore::new(Rc::default());
        let reset = store.create_registry();
        let kept = store.create_registry();
        store
            .put(reset, b"https://a.invalid/", Some(b"id"))
            .unwrap();
        store
            .put(kept, b"https://a.invalid/", Some(b"id"))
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
        assert_eq!(store.put(reset, b"https://a.invalid/", Some(b"id")), Some(link(2)));
    }

    #[test]
    fn a_shared_registry_lives_until_its_last_release() {
        let (mut store, registry) = store_with_registry();
        store.share(registry);
        store
            .put(registry, b"https://a.invalid/", None)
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
    fn handles_keep_their_store_after_the_role_root_is_gone() {
        let (hyperlinks, stored) = {
            let _core = crate::app::core::test_support::test_core();
            let hyperlinks = Hyperlinks::new(Rc::clone(
                _core
                    .ui_borrow()
                    .hyperlinks(),
            ));
            let stored = hyperlinks
                .put(b"https://example.invalid/", Some(b"id"))
                .expect("the link is stored");
            (hyperlinks, stored)
        };

        let shared = hyperlinks.clone();
        drop(hyperlinks);
        let hyperlink = shared
            .get(stored)
            .expect("the shared registry is still live");
        assert_eq!(hyperlink.uri(), b"https://example.invalid/");
        drop(shared);
    }

    #[test]
    fn each_role_root_has_its_own_external_id_sequence() {
        let first = role_first_external_id();
        let second = role_first_external_id();
        assert_eq!(first, b"tmux1");
        assert_eq!(second, b"tmux1");
    }

    fn role_first_external_id() -> BString {
        let _core = crate::app::core::test_support::test_core();
        let hyperlinks = Hyperlinks::new(Rc::clone(
            _core
                .ui_borrow()
                .hyperlinks(),
        ));
        let stored = hyperlinks
            .put(b"https://example.invalid/", None)
            .expect("the link is stored");
        hyperlinks
            .get(stored)
            .expect("the link is present")
            .external_id
            .clone()
    }
}
