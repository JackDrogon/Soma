use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::ops::Bound;

use bstr::BString;
use soma_kernel::model_key::{PaneKey, SessionGroupKey, SessionKey, WinLinkKey, WindowKey};
use soma_kernel::mux_id::{SessionId, WindowId};
use soma_kernel::owners::pinned_owners::{PinError, PinnedOwners};
use soma_kernel::owners::window_owners::{WindowOwners, WindowRemoveError, WindowUsage, WindowUseError};
use soma_kernel::pane_id::PaneId;
use soma_kernel::target::ResolvedTarget;
use soma_slots::slot_map::SlotMap;
use soma_text::strtonum;

use crate::session::session::Session;
use crate::session::session_group::SessionGroup;
use crate::target_navigator::TargetNavigator;
use crate::window::links::WinLinkMap;
use crate::window::pane::Pane;
use crate::window::win_link::WinLink;
use crate::window::window::Window;

/// Role-owned model storage with generational identities and separate public indexes.
/// Owner values are stored inline while pins and window links control reclamation;
/// detaching public indexes does not itself free retained storage. Internal keys are
/// meaningful only in this registry. Domain services commit relationships and end
/// the registry borrow before notifications, I/O, or returned-owner destruction.
#[derive(Default)]
pub struct ModelRegistry {
    sessions: PinnedOwners<SessionKey, Session>,
    session_names: BTreeMap<BString, SessionKey>,
    session_ids: BTreeMap<SessionId, SessionKey>,
    groups: SlotMap<SessionGroupKey, SessionGroup>,
    group_names: BTreeMap<BString, SessionGroupKey>,
    windows: WindowOwners<WindowKey, Window>,
    window_ids: BTreeMap<WindowId, WindowKey>,
    panes: PinnedOwners<PaneKey, Pane>,
    pane_ids: BTreeMap<PaneId, PaneKey>,
    winlinks: SlotMap<WinLinkKey, WinLink>,
    next_session_id: u32,
    next_window_id: u32,
    next_pane_id: u32,
    next_active_point: u32,
}

/// Indexed winlink queries within one registry borrow.
/// Does not retain links or windows; supplied maps remain owned by their sessions.
#[derive(Clone, Copy)]
pub struct WinLinks<'a> {
    registry: &'a ModelRegistry,
}

impl<'a> WinLinks<'a> {
    fn new(registry: &'a ModelRegistry) -> Self {
        Self {
            registry,
        }
    }

    /// Port of `winlink_find_by_window()`; finds the first matching association in index order.
    /// Stale link keys are skipped; returns `None` if no stored link has the given window key.
    pub fn winlink_by_window(&self, links: &WinLinkMap, window: WindowKey) -> Option<WinLinkKey> {
        links
            .values()
            .copied()
            .find(|&key| {
                self.registry
                    .winlink(key)
                    .is_some_and(|link| link.window_key() == Some(window))
            })
    }

    /// Port of `winlink_find_by_window_id()`; returns the first link to a live window with this public ID.
    /// Map entries must resolve to associated links; missing/destroyed windows do not match.
    pub fn winlink_by_window_id(&self, links: &WinLinkMap, id: WindowId) -> Option<WinLinkKey> {
        links
            .values()
            .copied()
            .find(|&key| {
                let link = self
                    .registry
                    .winlink(key)
                    .expect("session link disappeared");
                let window = self
                    .registry
                    .window(
                        link.window_key()
                            .expect("link has no window"),
                    );
                window.is_some_and(|window| window.id() == id)
            })
    }

    /// Ports `winlink_next_by_number()` and `winlink_previous_by_number()` with index-order wrapping.
    /// Link owners must exist and the wrap session must be nonempty; nonpositive counts leave the key unchanged.
    /// This lookup neither changes current selection nor records history.
    pub fn advance_winlink(
        &self,
        mut key: WinLinkKey,
        session: SessionKey,
        count: i32,
        forward: bool,
    ) -> WinLinkKey {
        for _ in 0..count {
            let link = self
                .registry
                .winlink(key)
                .expect("ordered link disappeared");
            let owner = self
                .registry
                .session(
                    link.session_key()
                        .expect("link owner key"),
                )
                .expect("link owner disappeared");
            let neighbor = if forward {
                owner.next_winlink_key(link.index())
            } else {
                owner.previous_winlink_key(link.index())
            };
            key = match neighbor {
                Some(key) => key,
                None => {
                    let session = self
                        .registry
                        .session(session)
                        .expect("session disappeared");
                    let mut links = session.winlink_keys();
                    if forward { links.next() } else { links.next_back() }.expect("cycling an empty session")
                }
            };
        }
        key
    }
}

impl ModelRegistry {
    /// Resolves a `%`-prefixed public pane ID; malformed and out-of-range IDs do not match.
    #[must_use]
    pub fn pane_key_by_id_text(&self, name: &[u8]) -> Option<PaneKey> {
        let digits = name.strip_prefix(b"%")?;
        let id = strtonum::strtonum(digits, 0, u32::MAX.into()).ok()?;
        self.pane_key_by_id(PaneId::new(id as u32))
    }

    /// Queries default targets within this registry borrow, without retaining model objects.
    pub fn targets(&self) -> TargetNavigator<'_> {
        TargetNavigator::new(self)
    }

    /// Creates empty role-local storage with public ID and active-point sequences starting at zero.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Checks that all four identities still form one live model relationship.
    /// A retained owner alone is insufficient: the session name, current link index,
    /// original window and pane membership must still agree. The snapshot index is not validated.
    pub fn target_is_live(&self, target: &ResolvedTarget) -> bool {
        let (Some(session), Some(winlink), Some(window), Some(pane)) =
            (target.session, target.winlink, target.window, target.pane)
        else {
            return false;
        };
        let Some(session_state) = self.session(session) else {
            return false;
        };
        if self.session_key_by_name(session_state.name()) != Some(session) {
            return false;
        }
        let Some(winlink_state) = self.winlink(winlink) else {
            return false;
        };
        if session_state
            .windows()
            .get(&winlink_state.index())
            != Some(&winlink)
            || winlink_state.window_key() != Some(window)
        {
            return false;
        }
        let Some(window) = self.window(window) else {
            return false;
        };
        self.pane(pane)
            .is_some()
            && window
                .panes()
                .contains(&pane)
    }

    /// Owns session storage with one initial pin, without binding its key or publishing indexes.
    pub(crate) fn insert_session(&mut self, value: Session) -> SessionKey {
        self.sessions
            .insert(value)
    }

    /// Consumes the next role-local public ID, matching `session_create()`'s wrapping u32 sequence.
    /// Does not reserve or index session storage; callers must still check naming collisions.
    pub(crate) fn allocate_session_id(&mut self) -> SessionId {
        let id = SessionId::new(self.next_session_id);
        // Public ids retain tmux's u32 sequence, including its eventual wrap.
        self.next_session_id = self
            .next_session_id
            .wrapping_add(1);
        id
    }

    /// The next public session ID to issue, without consuming it or reserving storage.
    pub fn next_session_id(&self) -> u32 {
        self.next_session_id
    }

    /// Publishes a registered session's owned byte name and public ID.
    /// Returns an existing same-name key without modifying either index, or `None`
    /// on insertion. The caller must detach old indexes before renaming and supply
    /// a unique public ID; this does not bind the owner's internal key or notify.
    pub fn index_session(&mut self, key: SessionKey) -> Option<SessionKey> {
        let session = self
            .sessions
            .get(key)
            .expect("indexed session is not registered");
        let name = session
            .name()
            .to_owned();
        let id = session.id();
        match self
            .session_names
            .entry(name)
        {
            Entry::Occupied(entry) => Some(*entry.get()),
            Entry::Vacant(entry) => {
                entry.insert(key);
                self.session_ids
                    .insert(id, key);
                None
            }
        }
    }

    /// Retires matching name/ID entries while leaving registered session storage and pins intact.
    /// Requires the owner to exist and still carry the indexed name/ID; unrelated
    /// entries are preserved. Must precede mutation of an indexed session's name.
    pub fn detach_session_indices(&mut self, key: SessionKey) {
        let session = self
            .sessions
            .get(key)
            .expect("detached session is not registered");
        let name = session
            .name()
            .to_owned();
        let id = session.id();
        if self
            .session_names
            .get(name.as_slice())
            == Some(&key)
        {
            self.session_names
                .remove(name.as_slice());
        }
        if self
            .session_ids
            .get(&id)
            == Some(&key)
        {
            self.session_ids
                .remove(&id);
        }
    }

    /// Retires all public session lookups without removing owners or releasing their pins.
    pub fn clear_session_indices(&mut self) {
        self.session_names
            .clear();
        self.session_ids
            .clear();
    }

    /// Resolves an exact raw byte name in the public index; absent/detached names yield `None`.
    pub fn session_key_by_name(&self, name: &[u8]) -> Option<SessionKey> {
        self.session_names
            .get(name)
            .copied()
    }

    /// Resolves a public session ID; absent or detached identities yield `None`.
    pub fn session_key_by_id(&self, id: SessionId) -> Option<SessionKey> {
        self.session_ids
            .get(&id)
            .copied()
    }

    /// Starts public session traversal in byte-name order, or `None` when the name index is empty.
    pub fn first_session_key(&self) -> Option<SessionKey> {
        self.session_names
            .values()
            .next()
            .copied()
    }

    /// Finds the first indexed session strictly after the raw byte name, without wrapping.
    /// Returns `None` at the end; the supplied name need not itself be indexed.
    pub fn next_session_key(&self, name: &[u8]) -> Option<SessionKey> {
        use std::ops::Bound;
        self.session_names
            .range::<[u8], _>((Bound::Excluded(name), Bound::Unbounded))
            .next()
            .map(|(_, key)| *key)
    }

    /// Snapshots sessions in byte-name order for callers that may re-enter.
    pub fn session_keys(&self) -> Vec<SessionKey> {
        let mut keys = Vec::new();
        let mut next = self.first_session_key();
        while let Some(key) = next {
            let session = self
                .session(key)
                .expect("indexed session disappeared");
            next = self.next_session_key(session.name());
            keys.push(key);
        }
        keys
    }

    /// Borrows session storage including detached owners; stale or removed keys yield `None`.
    pub fn session(&self, key: SessionKey) -> Option<&Session> {
        self.sessions
            .get(key)
    }

    /// Exclusively borrows retained session storage; stale or removed keys yield `None`.
    pub fn session_mut(&mut self, key: SessionKey) -> Option<&mut Session> {
        self.sessions
            .get_mut(key)
    }

    /// Acquires a session keep-alive pin and returns its count; missing keys or overflow are errors.
    pub(crate) fn pin_session(&mut self, key: SessionKey) -> Result<usize, PinError> {
        self.sessions
            .pin(key)
    }

    /// Releases one session pin without reclaiming; missing keys or no matching pin are errors.
    pub(crate) fn unpin_session(&mut self, key: SessionKey) -> Result<usize, PinError> {
        self.sessions
            .unpin(key)
    }

    /// Observes keep-alive pins on retained session storage, or `None` for a stale/removed key.
    pub(crate) fn session_pins(&self, key: SessionKey) -> Option<usize> {
        self.sessions
            .pins(key)
    }

    /// Takes unpinned session storage, or `None` when missing or still pinned.
    /// The caller must detach relationships/indexes first and drop the owner outside the borrow.
    pub(crate) fn remove_session(&mut self, key: SessionKey) -> Option<Session> {
        self.sessions
            .remove_unpinned(key)
    }

    /// Owns and indexes a session group by a copied byte name; the caller must ensure name uniqueness.
    /// Does not populate membership or publish group notifications.
    pub(crate) fn insert_group(&mut self, value: SessionGroup) -> SessionGroupKey {
        let name = BString::from(value.name());
        let key = self
            .groups
            .insert(value);
        self.group_names
            .insert(name, key);
        key
    }

    /// Borrows group storage for this registry lifetime, or `None` for stale/removed keys.
    pub fn group(&self, key: SessionGroupKey) -> Option<&SessionGroup> {
        self.groups
            .get(key)
    }

    /// Exclusively borrows group storage; stale or removed keys yield `None`.
    pub(crate) fn group_mut(&mut self, key: SessionGroupKey) -> Option<&mut SessionGroup> {
        self.groups
            .get_mut(key)
    }

    /// Resolves an exact raw byte group name, or `None` when not indexed.
    pub fn group_key(&self, name: &[u8]) -> Option<SessionGroupKey> {
        self.group_names
            .get(name)
            .copied()
    }

    /// Starts group traversal in byte-name order, or `None` for an empty index.
    pub fn first_group(&self) -> Option<SessionGroupKey> {
        self.group_names
            .values()
            .next()
            .copied()
    }

    /// Finds the group strictly after the supplied byte name without wrapping; end yields `None`.
    pub fn next_group(&self, name: &[u8]) -> Option<SessionGroupKey> {
        use std::ops::Bound;
        self.group_names
            .range::<[u8], _>((Bound::Excluded(name), Bound::Unbounded))
            .next()
            .map(|(_, key)| *key)
    }

    /// Detaches a group owner and its name index, returning `None` for a stale/removed key.
    /// Membership cleanup is the caller's responsibility; drop the returned owner after the borrow.
    pub(crate) fn remove_group(&mut self, key: SessionGroupKey) -> Option<SessionGroup> {
        let value = self
            .groups
            .remove(key)?;
        self.group_names
            .remove(value.name());
        Some(value)
    }

    /// Owns unindexed window storage with zero links and pins; binding/publishing is a separate commit.
    pub(crate) fn insert_window(&mut self, value: Window) -> WindowKey {
        self.windows
            .insert(value)
    }

    /// Consumes `window_create()`'s role-local wrapping public ID without indexing an owner.
    pub(crate) fn allocate_window_id(&mut self) -> WindowId {
        let id = WindowId::new(self.next_window_id);
        // Public ids retain tmux's u32 sequence, including its eventual wrap.
        self.next_window_id = self
            .next_window_id
            .wrapping_add(1);
        id
    }

    /// Consumes the wrapping active-pane rank used by tmux's `window_set_active_pane()`.
    /// This ordering counter is role-local and neither indexes nor retains a pane.
    pub(crate) fn allocate_active_point(&mut self) -> u32 {
        let active_point = self.next_active_point;
        // Active-pane ranks retain tmux's u32 sequence, including its eventual wrap.
        self.next_active_point = self
            .next_active_point
            .wrapping_add(1);
        active_point
    }

    /// Publishes a registered window's public ID without changing lifetime counts.
    /// Returns an existing same-ID key on collision, or `None` after insertion;
    /// binding the window's identity must precede this call.
    pub(crate) fn index_window(&mut self, key: WindowKey) -> Option<WindowKey> {
        let id = self
            .windows
            .get(key)
            .expect("indexed window is not registered")
            .id();
        match self
            .window_ids
            .entry(id)
        {
            Entry::Occupied(entry) => Some(*entry.get()),
            Entry::Vacant(entry) => {
                entry.insert(key);
                None
            }
        }
    }

    /// Retires only this registered window's matching public ID entry, retaining its storage.
    /// Relationships and link/pin counts must be managed separately by domain services.
    pub(crate) fn detach_window_index(&mut self, key: WindowKey) {
        let window = self
            .windows
            .get(key)
            .expect("detached window is not registered");
        let id = window.id();
        if self
            .window_ids
            .get(&id)
            == Some(&key)
        {
            self.window_ids
                .remove(&id);
        }
    }

    /// Clears public window traversal without removing storage or altering link/pin counts.
    pub fn clear_window_index(&mut self) {
        self.window_ids
            .clear();
    }

    /// Resolves a public window ID; absent or detached identities yield `None`.
    pub fn window_key_by_id(&self, id: WindowId) -> Option<WindowKey> {
        self.window_ids
            .get(&id)
            .copied()
    }

    /// Starts public window traversal in ID order, or `None` for an empty index.
    pub fn first_window_key(&self) -> Option<WindowKey> {
        self.window_ids
            .values()
            .next()
            .copied()
    }

    /// Iterates indexed window keys in public-ID order, excluding detached storage.
    pub(crate) fn window_keys(&self) -> impl DoubleEndedIterator<Item = WindowKey> + '_ {
        self.window_ids
            .values()
            .copied()
    }

    /// Finds the indexed window strictly after the given public ID; end yields `None`, without wrapping.
    pub fn next_window_key(&self, id: WindowId) -> Option<WindowKey> {
        self.window_ids
            .range((Bound::Excluded(id), Bound::Unbounded))
            .next()
            .map(|(_, key)| *key)
    }

    /// Borrows a semantically live window, rejecting stale, removed, or destroyed storage with `None`.
    pub fn window(&self, key: WindowKey) -> Option<&Window> {
        self.windows
            .get(key)
            .filter(|window| !window.destroyed())
    }

    /// Exclusively borrows a live window; destroyed or stale/removed owners yield `None`.
    pub fn window_mut(&mut self, key: WindowKey) -> Option<&mut Window> {
        self.windows
            .get_mut(key)
            .filter(|window| !window.destroyed())
    }

    /// Borrows relationship queries without extending the registry borrow or retaining sessions.
    pub fn session_records(&self) -> super::session::session_records::SessionRecords<'_> {
        super::session::session_records::SessionRecords::new(self)
    }

    /// Borrows winlink queries whose returned references cannot outlive this registry borrow.
    pub fn winlinks(&self) -> WinLinks<'_> {
        WinLinks::new(self)
    }

    /// Borrows exclusive link/index commits; callers perform notification effects after releasing the view.
    pub fn winlinks_mut(&mut self) -> super::window::win_links_mut::WinLinksMut<'_> {
        super::window::win_links_mut::WinLinksMut::new(self)
    }

    /// Borrows window/pane relationship queries without acquiring lifetime pins.
    pub(crate) fn window_registry(&self) -> super::window::window_registry::WindowRegistry<'_> {
        super::window::window_registry::WindowRegistry::new(self)
    }

    /// Borrows exclusive window/pane-order commits, keeping root notification and I/O effects outside.
    pub fn window_registry_mut(&mut self) -> super::window::window_registry_mut::WindowRegistryMut<'_> {
        super::window::window_registry_mut::WindowRegistryMut::new(self)
    }

    /// Storage remains addressable to panes after public window identity is gone.
    /// Returns `None` only for a stale/removed key, not for semantic destruction.
    pub fn window_storage(&self, key: WindowKey) -> Option<&Window> {
        self.windows
            .get(key)
    }

    /// Mutable storage of a window, including a destroyed one that is still retained.
    /// Stale/removed keys return `None`; the borrow does not restore public identity.
    pub fn window_storage_mut(&mut self, key: WindowKey) -> Option<&mut Window> {
        self.windows
            .get_mut(key)
    }

    /// Adds one shared link reference; missing storage or link-count overflow returns an error.
    /// The domain caller must pair this with release when removing that relationship.
    pub(crate) fn retain_window_link(&mut self, key: WindowKey) -> Result<usize, WindowUseError> {
        self.windows
            .retain_link(key)
    }

    /// Releases one shared link without reclaiming storage; missing keys or no link are errors.
    pub fn release_window_link(&mut self, key: WindowKey) -> Result<usize, WindowUseError> {
        self.windows
            .release_link(key)
    }

    /// Acquires a temporary window keep-alive pin; missing keys or pin overflow are errors.
    pub(crate) fn pin_window(&mut self, key: WindowKey) -> Result<usize, WindowUseError> {
        self.windows
            .pin(key)
    }

    /// Releases one temporary window pin without reclaiming; missing keys or no pin are errors.
    pub fn unpin_window(&mut self, key: WindowKey) -> Result<usize, WindowUseError> {
        self.windows
            .unpin(key)
    }

    /// Observes shared-link and temporary-pin counts, including destroyed storage; stale keys yield `None`.
    pub fn window_usage(&self, key: WindowKey) -> Option<WindowUsage> {
        self.windows
            .usage(key)
    }

    /// Take only the storage whose semantic teardown finished and whose panes are gone.
    /// Returns `Ok(None)` while not destroyed or still referenced by retained panes,
    /// `Missing` for stale/removed keys, or `InUse` if link/pin counts still block
    /// removal. The returned owner must be dropped after the registry borrow ends.
    pub(crate) fn take_destroyed_window_if_orphaned(
        &mut self,
        key: WindowKey,
    ) -> Result<Option<Window>, WindowRemoveError> {
        let window = self
            .windows
            .get(key)
            .ok_or(WindowRemoveError::Missing)?;
        if !window.destroyed()
            || self
                .panes
                .values()
                .any(|pane| pane.window_key() == Some(key))
        {
            return Ok(None);
        }
        self.windows
            .remove(key)
            .map(Some)
    }

    /// Owns pane storage with an initial pin; key binding, window membership, and ID indexing are separate.
    pub(crate) fn insert_pane(&mut self, value: Pane) -> PaneKey {
        self.panes
            .insert(value)
    }

    /// Consumes `window_pane_create()`'s role-local wrapping public ID without indexing storage.
    pub(crate) fn allocate_pane_id(&mut self) -> PaneId {
        let id = PaneId::new(self.next_pane_id);
        // Public ids retain tmux's u32 sequence, including its eventual wrap.
        self.next_pane_id = self
            .next_pane_id
            .wrapping_add(1);
        id
    }

    /// Publishes a registered pane's bound public ID without altering its pin count.
    /// Returns an existing same-ID key on collision, or `None` after insertion.
    pub(crate) fn index_pane(&mut self, key: PaneKey) -> Option<PaneKey> {
        let id = self
            .panes
            .get(key)
            .expect("indexed pane is not registered")
            .id();
        match self
            .pane_ids
            .entry(id)
        {
            Entry::Occupied(entry) => Some(*entry.get()),
            Entry::Vacant(entry) => {
                entry.insert(key);
                None
            }
        }
    }

    /// Retires this registered pane's matching public ID entry while retaining endpoint-close storage.
    pub(crate) fn detach_pane_index(&mut self, key: PaneKey) {
        let pane = self
            .panes
            .get(key)
            .expect("detached pane is not registered");
        let id = pane.id();
        if self
            .pane_ids
            .get(&id)
            == Some(&key)
        {
            self.pane_ids
                .remove(&id);
        }
    }

    /// Clears public pane lookup/traversal without removing retained owners or releasing pins.
    pub fn clear_pane_index(&mut self) {
        self.pane_ids
            .clear();
    }

    /// Resolves a public pane ID; absent or detached identities yield `None`.
    pub fn pane_key_by_id(&self, id: PaneId) -> Option<PaneKey> {
        self.pane_ids
            .get(&id)
            .copied()
    }

    /// Starts indexed pane traversal in public-ID order, or `None` for an empty index.
    pub fn first_pane_key(&self) -> Option<PaneKey> {
        self.pane_ids
            .values()
            .next()
            .copied()
    }

    /// Iterates indexed panes in public pane-ID order, excluding detached storage.
    pub fn pane_keys(&self) -> impl Iterator<Item = PaneKey> + '_ {
        self.pane_ids
            .values()
            .copied()
    }

    /// Finds the pane strictly after the public ID without wrapping; end yields `None`.
    pub fn next_pane_key(&self, id: PaneId) -> Option<PaneKey> {
        self.pane_ids
            .range((Bound::Excluded(id), Bound::Unbounded))
            .next()
            .map(|(_, key)| *key)
    }

    /// Borrows pane storage even after public detachment; stale or removed keys yield `None`.
    pub fn pane(&self, key: PaneKey) -> Option<&Pane> {
        self.panes
            .get(key)
    }

    /// Exclusively borrows retained pane storage; stale or removed keys yield `None`.
    pub fn pane_mut(&mut self, key: PaneKey) -> Option<&mut Pane> {
        self.panes
            .get_mut(key)
    }

    /// Releases a pane pin without reclaiming; missing keys or no matching pin are errors.
    pub(crate) fn unpin_pane(&mut self, key: PaneKey) -> Result<usize, PinError> {
        self.panes
            .unpin(key)
    }

    /// Observes pane keep-alive pins, or `None` for stale/removed storage.
    pub(crate) fn pane_pins(&self, key: PaneKey) -> Option<usize> {
        self.panes
            .pins(key)
    }

    /// Takes unpinned pane storage, or `None` when missing or still pinned.
    /// Detach indexes/relationships and finish endpoint closure first; drop outside the borrow.
    pub(crate) fn remove_pane(&mut self, key: PaneKey) -> Option<Pane> {
        self.panes
            .remove_unpinned(key)
    }

    /// Owns a winlink allocation without committing session/window relationships or reference counts.
    pub(crate) fn insert_winlink(&mut self, value: WinLink) -> WinLinkKey {
        self.winlinks
            .insert(value)
    }

    /// Borrows stored link state, or `None` for a stale/removed key; does not validate map membership.
    pub fn winlink(&self, key: WinLinkKey) -> Option<&WinLink> {
        self.winlinks
            .get(key)
    }

    /// Exclusively borrows stored link state; stale or removed keys yield `None`.
    pub fn winlink_mut(&mut self, key: WinLinkKey) -> Option<&mut WinLink> {
        self.winlinks
            .get_mut(key)
    }

    /// Snapshots a session's winlink keys in window-index order.
    /// Missing session storage yields `None`; the owned vector retains no links.
    pub fn session_winlink_keys(&self, key: SessionKey) -> Option<Vec<WinLinkKey>> {
        let session = self.session(key)?;
        Some(
            session
                .windows()
                .values()
                .copied()
                .collect(),
        )
    }

    /// Snapshots a window's pane keys in the window's existing pane order.
    /// Includes destroyed but retained windows; stale/removed storage yields `None`.
    /// The owned vector does not pin its panes.
    pub fn window_pane_keys(&self, key: WindowKey) -> Option<Vec<PaneKey>> {
        let window = self.window_storage(key)?;
        Some(
            window
                .panes()
                .to_vec(),
        )
    }

    /// Takes link storage, or `None` for a stale/removed key, without updating relationships.
    /// The caller must detach maps/history/window counts first and drop outside the borrow.
    pub fn remove_winlink(&mut self, key: WinLinkKey) -> Option<WinLink> {
        self.winlinks
            .remove(key)
    }

    /// Includes detached panes whose endpoint close barrier still retains storage.
    pub fn pane_storage_keys(&self) -> impl Iterator<Item = PaneKey> + '_ {
        self.panes
            .values()
            .map(Pane::model_key)
    }

    /// Includes detached panes whose endpoint close barrier still retains storage.
    pub fn panes_mut(&mut self) -> impl Iterator<Item = &mut Pane> {
        self.panes
            .values_mut()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::{MuxFixture, indexed_session};

    #[test]
    fn public_identity_counters_start_at_zero_and_are_role_local() {
        let mut first = ModelRegistry::new();
        let mut second = ModelRegistry::new();

        assert_eq!(first.next_session_id(), 0);
        assert_eq!(first.allocate_session_id(), SessionId::new(0));
        assert_eq!(first.allocate_session_id(), SessionId::new(1));
        assert_eq!(first.next_session_id(), 2);
        assert_eq!(second.allocate_session_id(), SessionId::new(0));

        assert_eq!(first.allocate_window_id(), WindowId::new(0));
        assert_eq!(first.allocate_window_id(), WindowId::new(1));
        assert_eq!(second.allocate_window_id(), WindowId::new(0));
        assert_eq!(first.allocate_pane_id(), PaneId::new(0));
        assert_eq!(first.allocate_pane_id(), PaneId::new(1));
        assert_eq!(second.allocate_pane_id(), PaneId::new(0));
        assert_eq!(first.allocate_active_point(), 0);
        assert_eq!(first.allocate_active_point(), 1);
        assert_eq!(second.allocate_active_point(), 0);
    }

    #[test]
    fn target_liveness_requires_current_model_relationships_not_the_snapshot_index() {
        let fixture = MuxFixture::new();
        let session = fixture
            .mux()
            .with_registry_mut(|registry| indexed_session(registry, b"target", 0, 0));
        let winlink = fixture.link_window(session, 3, b"window");
        let other_link = fixture.link_window(session, 9, b"other");
        fixture
            .mux()
            .with_registry_mut(|registry| {
                let window = registry
                    .winlink(winlink)
                    .unwrap()
                    .window_key()
                    .unwrap();
                let pane = registry
                    .window(window)
                    .unwrap()
                    .active_key()
                    .unwrap();
                let target = ResolvedTarget {
                    session: Some(session),
                    winlink: Some(winlink),
                    window: Some(window),
                    pane: Some(pane),
                    index: None,
                };
                for index in [None, Some(i32::MIN), Some(-1), Some(0), Some(3), Some(i32::MAX)] {
                    assert!(registry.target_is_live(&ResolvedTarget {
                        index,
                        ..target
                    }));
                }
                for partial in [
                    ResolvedTarget {
                        session: None,
                        ..target
                    },
                    ResolvedTarget {
                        winlink: None,
                        ..target
                    },
                    ResolvedTarget {
                        window: None,
                        ..target
                    },
                    ResolvedTarget {
                        pane: None,
                        ..target
                    },
                ] {
                    assert!(!registry.target_is_live(&partial), "partial target validated");
                }

                registry.detach_session_indices(session);
                assert!(
                    registry
                        .session(session)
                        .is_some(),
                    "session owner was not retained"
                );
                assert!(!registry.target_is_live(&target), "unindexed session validated");
                assert_eq!(registry.index_session(session), None);
                assert!(registry.target_is_live(&target));

                registry
                    .session_mut(session)
                    .unwrap()
                    .windows_mut()
                    .remove(&3);
                assert!(
                    registry
                        .winlink(winlink)
                        .is_some(),
                    "link owner was not retained"
                );
                assert!(!registry.target_is_live(&target), "unindexed link validated");
                registry
                    .session_mut(session)
                    .unwrap()
                    .windows_mut()
                    .insert(3, winlink);
                assert!(registry.target_is_live(&target));

                let other_window = registry
                    .winlink(other_link)
                    .unwrap()
                    .window_key()
                    .unwrap();
                registry
                    .winlink_mut(winlink)
                    .unwrap()
                    .link_window(other_window);
                assert!(!registry.target_is_live(&target), "link pointing at another window validated");
                registry
                    .winlink_mut(winlink)
                    .unwrap()
                    .link_window(window);
                assert!(registry.target_is_live(&target));

                registry
                    .window_mut(window)
                    .unwrap()
                    .remove_pane_order(pane);
                assert!(
                    registry
                        .pane(pane)
                        .is_some(),
                    "pane owner was not retained"
                );
                assert!(!registry.target_is_live(&target), "pane outside the window validated");
                registry
                    .window_mut(window)
                    .unwrap()
                    .insert_pane_at(0, 0, pane);
                assert!(registry.target_is_live(&target));

                registry
                    .window_mut(window)
                    .unwrap()
                    .mark_destroyed();
                assert!(
                    registry
                        .window_storage(window)
                        .is_some()
                );
                assert!(!registry.target_is_live(&target), "destroyed window storage validated");
            });
    }
}
