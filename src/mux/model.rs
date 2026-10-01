use bstr::BString;
use std::collections::BTreeMap;
use std::num::NonZeroU64;

use crate::app::file::ClientFile;
use crate::app::server_client::Client;
use crate::command::cmd_run_shell::RunShellState;
use crate::events::monitor::MonitorSet;
use crate::format::FormatJob;
use crate::mux::{PaneId, SessionId, WindowId};
use crate::runtime::slots::{GenerationalKey, GenerationalSlots};

// This compatibility name remains until model fields and call sites import CoreHandle directly.
pub(crate) use crate::app::core::CoreHandle as ModelHandle;

use super::session::{Session, SessionGroup};
use super::window::{Pane, WinLink, Window};

macro_rules! model_key {
    ($name:ident) => {
        #[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
        #[repr(transparent)]
        pub(crate) struct $name(NonZeroU64);

        impl GenerationalKey for $name {
            fn from_parts(slot: u32, generation: u32) -> Option<Self> {
                if slot == 0 || generation == 0 {
                    return None;
                }
                Some(Self(NonZeroU64::new((u64::from(generation) << 32) | u64::from(slot))?))
            }

            fn slot(self) -> u32 {
                self.0.get() as u32
            }

            fn generation(self) -> u32 {
                (self.0.get() >> 32) as u32
            }
        }
    };
}

model_key!(SessionKey);
model_key!(SessionGroupKey);
model_key!(WindowKey);
model_key!(PaneKey);
model_key!(WinLinkKey);
model_key!(LayoutNodeKey);
model_key!(ClientKey);
model_key!(MonitorKey);
model_key!(RunShellKey);
model_key!(ClientFileKey);
model_key!(FormatJobKey);

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub(crate) enum FileScope {
    Client(ClientKey),
    Role,
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub(crate) enum FormatJobScope {
    Client(ClientKey),
    Role,
}

struct Owners<K, T> {
    entries: GenerationalSlots<K, Box<T>>,
}

impl<K, T> Default for Owners<K, T> {
    fn default() -> Self {
        Self {
            entries: GenerationalSlots::default(),
        }
    }
}

impl<K: GenerationalKey, T> Owners<K, T> {
    fn try_insert(&mut self, value: Box<T>) -> Result<K, Box<T>> {
        self.entries
            .try_insert(value)
    }

    fn get(&self, key: K) -> Option<&T> {
        self.entries
            .get(key)
            .map(Box::as_ref)
    }

    fn get_mut(&mut self, key: K) -> Option<&mut T> {
        self.entries
            .get_mut(key)
            .map(Box::as_mut)
    }

    fn remove(&mut self, key: K) -> Option<Box<T>> {
        self.entries
            .remove(key)
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct WindowUsage {
    pub(crate) links: usize,
    pub(crate) pins: usize,
}

struct WindowEntry<T> {
    value: Box<T>,
    usage: WindowUsage,
}

struct WindowOwners<K, T> {
    entries: GenerationalSlots<K, WindowEntry<T>>,
}

impl<K, T> Default for WindowOwners<K, T> {
    fn default() -> Self {
        Self {
            entries: GenerationalSlots::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum WindowUseError {
    Missing,
    LinkOverflow,
    PinOverflow,
    NoLink,
    NoPin,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum WindowRemoveError {
    Missing,
    InUse(WindowUsage),
}

impl<K: GenerationalKey, T> WindowOwners<K, T> {
    fn try_insert(&mut self, value: Box<T>) -> Result<K, Box<T>> {
        self.entries
            .try_insert(WindowEntry {
                value,
                usage: WindowUsage::default(),
            })
            .map_err(|entry| entry.value)
    }

    fn get(&self, key: K) -> Option<&T> {
        self.entries
            .get(key)
            .map(|entry| {
                entry
                    .value
                    .as_ref()
            })
    }

    fn get_mut(&mut self, key: K) -> Option<&mut T> {
        self.entries
            .get_mut(key)
            .map(|entry| {
                entry
                    .value
                    .as_mut()
            })
    }

    fn retain_link(&mut self, key: K) -> Result<usize, WindowUseError> {
        let entry = self
            .entries
            .get_mut(key)
            .ok_or(WindowUseError::Missing)?;
        entry
            .usage
            .links = entry
            .usage
            .links
            .checked_add(1)
            .ok_or(WindowUseError::LinkOverflow)?;
        Ok(entry
            .usage
            .links)
    }

    fn release_link(&mut self, key: K) -> Result<usize, WindowUseError> {
        let entry = self
            .entries
            .get_mut(key)
            .ok_or(WindowUseError::Missing)?;
        entry
            .usage
            .links = entry
            .usage
            .links
            .checked_sub(1)
            .ok_or(WindowUseError::NoLink)?;
        Ok(entry
            .usage
            .links)
    }

    fn pin(&mut self, key: K) -> Result<usize, WindowUseError> {
        let entry = self
            .entries
            .get_mut(key)
            .ok_or(WindowUseError::Missing)?;
        entry
            .usage
            .pins = entry
            .usage
            .pins
            .checked_add(1)
            .ok_or(WindowUseError::PinOverflow)?;
        Ok(entry
            .usage
            .pins)
    }

    fn unpin(&mut self, key: K) -> Result<usize, WindowUseError> {
        let entry = self
            .entries
            .get_mut(key)
            .ok_or(WindowUseError::Missing)?;
        entry
            .usage
            .pins = entry
            .usage
            .pins
            .checked_sub(1)
            .ok_or(WindowUseError::NoPin)?;
        Ok(entry
            .usage
            .pins)
    }

    fn usage(&self, key: K) -> Option<WindowUsage> {
        self.entries
            .get(key)
            .map(|entry| entry.usage)
    }

    fn remove(&mut self, key: K) -> Result<Box<T>, WindowRemoveError> {
        let usage = self
            .usage(key)
            .ok_or(WindowRemoveError::Missing)?;
        if usage != WindowUsage::default() {
            return Err(WindowRemoveError::InUse(usage));
        }
        Ok(self
            .entries
            .remove(key)
            .expect("checked window entry disappeared")
            .value)
    }
}

struct PinnedOwners<K, T> {
    owners: WindowOwners<K, T>,
}

impl<K, T> Default for PinnedOwners<K, T> {
    fn default() -> Self {
        Self {
            owners: WindowOwners::default(),
        }
    }
}

impl<K: GenerationalKey, T> PinnedOwners<K, T> {
    fn try_insert(&mut self, value: Box<T>) -> Result<K, Box<T>> {
        let key = self
            .owners
            .try_insert(value)?;
        self.owners
            .pin(key)
            .expect("new owner disappeared before its initial pin");
        Ok(key)
    }

    fn get(&self, key: K) -> Option<&T> {
        self.owners
            .get(key)
    }

    fn get_mut(&mut self, key: K) -> Option<&mut T> {
        self.owners
            .get_mut(key)
    }

    fn pin(&mut self, key: K) -> Result<usize, WindowUseError> {
        self.owners
            .pin(key)
    }

    fn unpin(&mut self, key: K) -> Result<usize, WindowUseError> {
        self.owners
            .unpin(key)
    }

    fn pins(&self, key: K) -> Option<usize> {
        self.owners
            .usage(key)
            .map(|usage| usage.pins)
    }

    fn remove_unpinned(&mut self, key: K) -> Option<Box<T>> {
        self.owners
            .remove(key)
            .ok()
    }
}

#[derive(Default)]
pub(crate) struct ModelRegistry {
    sessions: PinnedOwners<SessionKey, Session>,
    session_names: BTreeMap<BString, SessionKey>,
    session_ids: BTreeMap<SessionId, SessionKey>,
    groups: Owners<SessionGroupKey, SessionGroup>,
    group_names: BTreeMap<BString, SessionGroupKey>,
    windows: WindowOwners<WindowKey, Window>,
    window_ids: BTreeMap<WindowId, WindowKey>,
    panes: PinnedOwners<PaneKey, Pane>,
    pane_ids: BTreeMap<PaneId, PaneKey>,
    winlinks: Owners<WinLinkKey, WinLink>,
    clients: PinnedOwners<ClientKey, Client>,
    client_order: Vec<ClientKey>,
    monitors: Owners<MonitorKey, MonitorSet>,
    run_shells: Owners<RunShellKey, RunShellState>,
    client_files: Owners<ClientFileKey, ClientFile>,
    client_file_index: BTreeMap<(FileScope, i32), ClientFileKey>,
    format_jobs: Owners<FormatJobKey, FormatJob>,
    format_job_index: BTreeMap<(FormatJobScope, u32, Vec<u8>), FormatJobKey>,
    next_session_id: u32,
    next_window_id: u32,
    next_pane_id: u32,
    next_active_point: u32,
}

impl ModelRegistry {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn try_insert_session(&mut self, value: Box<Session>) -> Result<SessionKey, Box<Session>> {
        self.sessions
            .try_insert(value)
    }

    pub(crate) fn allocate_session_id(&mut self) -> SessionId {
        let id = SessionId::new(self.next_session_id);
        // Public ids retain tmux's u32 sequence, including its eventual wrap.
        self.next_session_id = self
            .next_session_id
            .wrapping_add(1);
        id
    }

    pub(crate) fn next_session_id(&self) -> u32 {
        self.next_session_id
    }

    pub(crate) fn index_session(&mut self, key: SessionKey) -> Option<SessionKey> {
        let session = self
            .sessions
            .get(key)
            .expect("indexed session is not registered");
        let name = session
            .name
            .clone();
        let id = session.id;
        match self
            .session_names
            .entry(name)
        {
            std::collections::btree_map::Entry::Occupied(entry) => Some(*entry.get()),
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(key);
                self.session_ids
                    .insert(id, key);
                None
            }
        }
    }

    pub(crate) fn detach_session_indices(&mut self, key: SessionKey) {
        let session = self
            .sessions
            .get(key)
            .expect("detached session is not registered");
        let name = session
            .name
            .clone();
        let id = session.id;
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

    pub(crate) fn clear_session_indices(&mut self) {
        self.session_names
            .clear();
        self.session_ids
            .clear();
    }

    pub(crate) fn session_key_by_name(&self, name: &[u8]) -> Option<SessionKey> {
        self.session_names
            .get(name)
            .copied()
    }

    pub(crate) fn session_key_by_id(&self, id: SessionId) -> Option<SessionKey> {
        self.session_ids
            .get(&id)
            .copied()
    }

    pub(crate) fn first_session_key(&self) -> Option<SessionKey> {
        self.session_names
            .values()
            .next()
            .copied()
    }

    pub(crate) fn next_session_key(&self, name: &[u8]) -> Option<SessionKey> {
        use std::ops::Bound;
        self.session_names
            .range::<[u8], _>((Bound::Excluded(name), Bound::Unbounded))
            .next()
            .map(|(_, key)| *key)
    }

    pub(crate) fn session(&self, key: SessionKey) -> Option<&Session> {
        self.sessions
            .get(key)
    }

    pub(crate) fn session_mut(&mut self, key: SessionKey) -> Option<&mut Session> {
        self.sessions
            .get_mut(key)
    }

    pub(crate) fn pin_session(&mut self, key: SessionKey) -> Result<usize, WindowUseError> {
        self.sessions
            .pin(key)
    }

    pub(crate) fn unpin_session(&mut self, key: SessionKey) -> Result<usize, WindowUseError> {
        self.sessions
            .unpin(key)
    }

    pub(crate) fn session_pins(&self, key: SessionKey) -> Option<usize> {
        self.sessions
            .pins(key)
    }

    pub(crate) fn remove_session(&mut self, key: SessionKey) -> Option<Box<Session>> {
        self.sessions
            .remove_unpinned(key)
    }

    pub(crate) fn insert_group(&mut self, value: Box<SessionGroup>) -> SessionGroupKey {
        let name = value
            .name
            .clone();
        let key = self
            .groups
            .try_insert(value)
            .unwrap_or_else(|_| panic!("session group slots exhausted"));
        self.group_names
            .insert(name, key);
        key
    }

    pub(crate) fn group(&self, key: SessionGroupKey) -> Option<&SessionGroup> {
        self.groups
            .get(key)
    }

    pub(crate) fn group_mut(&mut self, key: SessionGroupKey) -> Option<&mut SessionGroup> {
        self.groups
            .get_mut(key)
    }

    pub(crate) fn group_key(&self, name: &[u8]) -> Option<SessionGroupKey> {
        self.group_names
            .get(name)
            .copied()
    }

    pub(crate) fn first_group(&self) -> Option<SessionGroupKey> {
        self.group_names
            .values()
            .next()
            .copied()
    }

    pub(crate) fn next_group(&self, name: &[u8]) -> Option<SessionGroupKey> {
        use std::ops::Bound;
        self.group_names
            .range::<[u8], _>((Bound::Excluded(name), Bound::Unbounded))
            .next()
            .map(|(_, key)| *key)
    }

    pub(crate) fn remove_group(&mut self, key: SessionGroupKey) -> Option<Box<SessionGroup>> {
        let value = self
            .groups
            .remove(key)?;
        self.group_names
            .remove(
                value
                    .name
                    .as_slice(),
            );
        Some(value)
    }

    pub(crate) fn try_insert_window(&mut self, value: Box<Window>) -> Result<WindowKey, Box<Window>> {
        self.windows
            .try_insert(value)
    }

    pub(crate) fn allocate_window_id(&mut self) -> WindowId {
        let id = WindowId::new(self.next_window_id);
        // Public ids retain tmux's u32 sequence, including its eventual wrap.
        self.next_window_id = self
            .next_window_id
            .wrapping_add(1);
        id
    }

    pub(crate) fn allocate_active_point(&mut self) -> u32 {
        let active_point = self.next_active_point;
        // Active-pane ranks retain tmux's u32 sequence, including its eventual wrap.
        self.next_active_point = self
            .next_active_point
            .wrapping_add(1);
        active_point
    }

    pub(crate) fn index_window(&mut self, key: WindowKey) -> Option<WindowKey> {
        let id = self
            .windows
            .get(key)
            .expect("indexed window is not registered")
            .id;
        match self
            .window_ids
            .entry(id)
        {
            std::collections::btree_map::Entry::Occupied(entry) => Some(*entry.get()),
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(key);
                None
            }
        }
    }

    pub(crate) fn detach_window_index(&mut self, key: WindowKey) {
        let window = self
            .windows
            .get(key)
            .expect("detached window is not registered");
        let id = window.id;
        if self
            .window_ids
            .get(&id)
            == Some(&key)
        {
            self.window_ids
                .remove(&id);
        }
    }

    pub(crate) fn clear_window_index(&mut self) {
        self.window_ids
            .clear();
    }

    pub(crate) fn window_key_by_id(&self, id: WindowId) -> Option<WindowKey> {
        self.window_ids
            .get(&id)
            .copied()
    }

    pub(crate) fn first_window_key(&self) -> Option<WindowKey> {
        self.window_ids
            .values()
            .next()
            .copied()
    }

    pub(crate) fn window_keys(&self) -> impl DoubleEndedIterator<Item = WindowKey> + '_ {
        self.window_ids
            .values()
            .copied()
    }

    pub(crate) fn next_window_key(&self, id: WindowId) -> Option<WindowKey> {
        self.window_ids
            .range((std::ops::Bound::Excluded(id), std::ops::Bound::Unbounded))
            .next()
            .map(|(_, key)| *key)
    }

    pub(crate) fn window(&self, key: WindowKey) -> Option<&Window> {
        self.windows
            .get(key)
            .filter(|window| !window.destroyed)
    }

    pub(crate) fn window_mut(&mut self, key: WindowKey) -> Option<&mut Window> {
        self.windows
            .get_mut(key)
            .filter(|window| !window.destroyed)
    }

    pub(crate) fn session_records(&self) -> super::session::SessionRecords<'_> {
        super::session::SessionRecords::new(self)
    }

    pub(crate) fn winlinks(&self) -> super::window::WinLinks<'_> {
        super::window::WinLinks::new(self)
    }

    pub(crate) fn winlinks_mut(&mut self) -> super::window::WinLinksMut<'_> {
        super::window::WinLinksMut::new(self)
    }

    pub(crate) fn window_registry(&self) -> super::window::WindowRegistry<'_> {
        super::window::WindowRegistry::new(self)
    }

    pub(crate) fn window_registry_mut(&mut self) -> super::window::WindowRegistryMut<'_> {
        super::window::WindowRegistryMut::new(self)
    }

    /// Storage remains addressable to panes after public window identity is gone.
    pub(crate) fn window_storage(&self, key: WindowKey) -> Option<&Window> {
        self.windows
            .get(key)
    }

    /// Mutable storage of a window, including a destroyed one that is still retained.
    pub(crate) fn window_storage_mut(&mut self, key: WindowKey) -> Option<&mut Window> {
        self.windows
            .get_mut(key)
    }

    pub(crate) fn retain_window_link(&mut self, key: WindowKey) -> Result<usize, WindowUseError> {
        self.windows
            .retain_link(key)
    }

    pub(crate) fn release_window_link(&mut self, key: WindowKey) -> Result<usize, WindowUseError> {
        self.windows
            .release_link(key)
    }

    pub(crate) fn pin_window(&mut self, key: WindowKey) -> Result<usize, WindowUseError> {
        self.windows
            .pin(key)
    }

    pub(crate) fn unpin_window(&mut self, key: WindowKey) -> Result<usize, WindowUseError> {
        self.windows
            .unpin(key)
    }

    pub(crate) fn window_usage(&self, key: WindowKey) -> Option<WindowUsage> {
        self.windows
            .usage(key)
    }

    /// Take only the storage whose semantic teardown finished and whose panes are gone.
    pub(crate) fn take_destroyed_window_if_orphaned(
        &mut self,
        key: WindowKey,
    ) -> Result<Option<Box<Window>>, WindowRemoveError> {
        let window = self
            .windows
            .get(key)
            .ok_or(WindowRemoveError::Missing)?;
        if !window.destroyed
            || self
                .panes
                .owners
                .entries
                .values()
                .any(|entry| {
                    entry
                        .value
                        .window
                        == Some(key)
                })
        {
            return Ok(None);
        }
        self.windows
            .remove(key)
            .map(Some)
    }

    pub(crate) fn try_insert_pane(&mut self, value: Box<Pane>) -> Result<PaneKey, Box<Pane>> {
        self.panes
            .try_insert(value)
    }

    pub(crate) fn allocate_pane_id(&mut self) -> PaneId {
        let id = PaneId::new(self.next_pane_id);
        // Public ids retain tmux's u32 sequence, including its eventual wrap.
        self.next_pane_id = self
            .next_pane_id
            .wrapping_add(1);
        id
    }

    pub(crate) fn index_pane(&mut self, key: PaneKey) -> Option<PaneKey> {
        let id = self
            .panes
            .get(key)
            .expect("indexed pane is not registered")
            .id;
        match self
            .pane_ids
            .entry(id)
        {
            std::collections::btree_map::Entry::Occupied(entry) => Some(*entry.get()),
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(key);
                None
            }
        }
    }

    pub(crate) fn detach_pane_index(&mut self, key: PaneKey) {
        let pane = self
            .panes
            .get(key)
            .expect("detached pane is not registered");
        let id = pane.id;
        if self
            .pane_ids
            .get(&id)
            == Some(&key)
        {
            self.pane_ids
                .remove(&id);
        }
    }

    pub(crate) fn clear_pane_index(&mut self) {
        self.pane_ids
            .clear();
    }

    pub(crate) fn pane_key_by_id(&self, id: PaneId) -> Option<PaneKey> {
        self.pane_ids
            .get(&id)
            .copied()
    }

    pub(crate) fn first_pane_key(&self) -> Option<PaneKey> {
        self.pane_ids
            .values()
            .next()
            .copied()
    }

    /// Iterates indexed panes in public pane-ID order, excluding detached storage.
    pub(crate) fn pane_keys(&self) -> impl Iterator<Item = PaneKey> + '_ {
        self.pane_ids
            .values()
            .copied()
    }

    pub(crate) fn next_pane_key(&self, id: PaneId) -> Option<PaneKey> {
        self.pane_ids
            .range((std::ops::Bound::Excluded(id), std::ops::Bound::Unbounded))
            .next()
            .map(|(_, key)| *key)
    }

    pub(crate) fn pane(&self, key: PaneKey) -> Option<&Pane> {
        self.panes
            .get(key)
    }

    pub(crate) fn pane_mut(&mut self, key: PaneKey) -> Option<&mut Pane> {
        self.panes
            .get_mut(key)
    }

    pub(crate) fn pin_pane(&mut self, key: PaneKey) -> Result<usize, WindowUseError> {
        self.panes
            .pin(key)
    }

    pub(crate) fn unpin_pane(&mut self, key: PaneKey) -> Result<usize, WindowUseError> {
        self.panes
            .unpin(key)
    }

    pub(crate) fn pane_pins(&self, key: PaneKey) -> Option<usize> {
        self.panes
            .pins(key)
    }

    pub(crate) fn remove_pane(&mut self, key: PaneKey) -> Option<Box<Pane>> {
        self.panes
            .remove_unpinned(key)
    }

    pub(crate) fn try_insert_winlink(&mut self, value: Box<WinLink>) -> Result<WinLinkKey, Box<WinLink>> {
        self.winlinks
            .try_insert(value)
    }

    pub(crate) fn winlink(&self, key: WinLinkKey) -> Option<&WinLink> {
        self.winlinks
            .get(key)
    }

    pub(crate) fn winlink_mut(&mut self, key: WinLinkKey) -> Option<&mut WinLink> {
        self.winlinks
            .get_mut(key)
    }

    /// Snapshots a session's winlink keys in window-index order.
    pub(crate) fn session_winlink_keys(&self, key: SessionKey) -> Option<Vec<WinLinkKey>> {
        let session = self.session(key)?;
        Some(
            session
                .windows
                .values()
                .copied()
                .collect(),
        )
    }

    /// Snapshots a window's pane keys in the window's existing pane order.
    pub(crate) fn window_pane_keys(&self, key: WindowKey) -> Option<Vec<PaneKey>> {
        let window = self.window_storage(key)?;
        Some(
            window
                .panes
                .clone(),
        )
    }

    pub(crate) fn remove_winlink(&mut self, key: WinLinkKey) -> Option<Box<WinLink>> {
        self.winlinks
            .remove(key)
    }

    /// Includes detached panes whose endpoint close barrier still retains storage.
    pub(crate) fn pane_storage_keys(&self) -> impl Iterator<Item = PaneKey> + '_ {
        let entries = self
            .panes
            .owners
            .entries
            .values();
        entries.map(|entry| {
            entry
                .value
                .model_key()
        })
    }

    /// Includes detached panes whose endpoint close barrier still retains storage.
    pub(crate) fn panes_mut(&mut self) -> impl Iterator<Item = &mut Pane> {
        let entries = self
            .panes
            .owners
            .entries
            .values_mut();
        entries.map(|entry| {
            entry
                .value
                .as_mut()
        })
    }

    pub(crate) fn try_insert_client(&mut self, value: Box<Client>) -> Result<ClientKey, Box<Client>> {
        if self
            .client_order
            .try_reserve(1)
            .is_err()
        {
            return Err(value);
        }
        let key = self
            .clients
            .try_insert(value)?;
        self.client_order
            .push(key);
        Ok(key)
    }

    pub(crate) fn client(&self, key: ClientKey) -> Option<&Client> {
        self.clients
            .get(key)
    }

    pub(crate) fn client_session(&self, client: ClientKey) -> Option<&Session> {
        let session = self
            .client(client)?
            .session_key()?;
        self.session(session)
    }

    pub(crate) fn client_current_window(&self, client: ClientKey) -> Option<&Window> {
        let session = self.client_session(client)?;
        let winlink = self.winlink(session.current_key()?)?;
        self.window(winlink.window_key()?)
    }

    /// Resolves a public pane id only when its window is linked to the client's session.
    pub(crate) fn client_pane_key(&self, client: ClientKey, pane: PaneId) -> Option<PaneKey> {
        let session = self.client_session(client)?;
        let pane = self.pane_key_by_id(pane)?;
        let window = self
            .pane(pane)?
            .window_key()?;
        for winlink in session
            .windows
            .values()
        {
            let Some(winlink) = self.winlink(*winlink) else {
                continue;
            };
            if winlink.window_key() == Some(window) {
                return Some(pane);
            }
        }
        None
    }

    pub(crate) fn client_mut(&mut self, key: ClientKey) -> Option<&mut Client> {
        self.clients
            .get_mut(key)
    }

    /// Includes detached clients retained until their deferred cleanup completes.
    pub(crate) fn clients(&self) -> impl Iterator<Item = &Client> {
        let entries = self
            .clients
            .owners
            .entries
            .values();
        entries.map(|entry| {
            entry
                .value
                .as_ref()
        })
    }

    /// Includes detached clients still retained by an endpoint or payload pin.
    #[cfg(soma_internal_resource_probe)]
    pub(crate) fn retained_clients(&self) -> impl Iterator<Item = &Client> {
        self.clients
            .owners
            .entries
            .values()
            .map(|entry| {
                entry
                    .value
                    .as_ref()
            })
    }

    pub(crate) fn client_keys(&self) -> Vec<ClientKey> {
        self.client_order
            .clone()
    }

    /// Includes detached clients retained by their endpoint close barrier.
    pub(crate) fn client_storage_keys(&self) -> impl Iterator<Item = ClientKey> + '_ {
        let entries = &self
            .clients
            .owners
            .entries;
        entries.keys()
    }

    pub(crate) fn active_client(&self, key: ClientKey) -> Option<&Client> {
        if !self
            .client_order
            .contains(&key)
        {
            return None;
        }
        self.client(key)
    }

    pub(crate) fn first_client(&self) -> Option<&Client> {
        let key = self
            .client_order
            .first()?;
        self.client(*key)
    }

    pub(crate) fn has_active_clients(&self) -> bool {
        !self
            .client_order
            .is_empty()
    }

    pub(crate) fn detach_client(&mut self, key: ClientKey) -> bool {
        let Some(index) = self
            .client_order
            .iter()
            .position(|candidate| *candidate == key)
        else {
            return false;
        };
        self.client_order
            .remove(index);
        true
    }

    #[cfg(test)]
    pub(crate) fn restore_client_order_for_test(&mut self, key: ClientKey) {
        assert!(
            self.client(key)
                .is_some(),
            "restored client is not registered"
        );
        assert!(
            !self
                .client_order
                .contains(&key),
            "restored client is already active"
        );
        self.client_order
            .push(key);
    }

    pub(crate) fn pin_client(&mut self, key: ClientKey) -> Result<usize, WindowUseError> {
        self.clients
            .pin(key)
    }

    pub(crate) fn unpin_client(&mut self, key: ClientKey) -> Result<usize, WindowUseError> {
        self.clients
            .unpin(key)
    }

    pub(crate) fn client_pins(&self, key: ClientKey) -> Option<usize> {
        self.clients
            .pins(key)
    }

    pub(crate) fn remove_client(&mut self, key: ClientKey) -> Option<Box<Client>> {
        if self
            .client_order
            .contains(&key)
        {
            return None;
        }
        self.clients
            .remove_unpinned(key)
    }

    pub(crate) fn try_insert_monitor(&mut self, value: Box<MonitorSet>) -> Result<MonitorKey, Box<MonitorSet>> {
        self.monitors
            .try_insert(value)
    }

    pub(crate) fn monitor_mut(&mut self, key: MonitorKey) -> Option<&mut MonitorSet> {
        self.monitors
            .get_mut(key)
    }

    pub(crate) fn remove_monitor(&mut self, key: MonitorKey) -> Option<Box<MonitorSet>> {
        self.monitors
            .remove(key)
    }

    pub(crate) fn try_insert_run_shell(
        &mut self,
        value: Box<RunShellState>,
    ) -> Result<RunShellKey, Box<RunShellState>> {
        self.run_shells
            .try_insert(value)
    }

    pub(crate) fn run_shell_mut(&mut self, key: RunShellKey) -> Option<&mut RunShellState> {
        self.run_shells
            .get_mut(key)
    }

    pub(crate) fn remove_run_shell(&mut self, key: RunShellKey) -> Option<Box<RunShellState>> {
        self.run_shells
            .remove(key)
    }

    pub(crate) fn try_insert_client_file(
        &mut self,
        scope: FileScope,
        stream: i32,
        value: Box<ClientFile>,
    ) -> Result<ClientFileKey, Box<ClientFile>> {
        if self
            .client_file_index
            .contains_key(&(scope, stream))
        {
            return Err(value);
        }
        let key = self
            .client_files
            .try_insert(value)?;
        self.client_file_index
            .insert((scope, stream), key);
        Ok(key)
    }

    pub(crate) fn client_file(&self, key: ClientFileKey) -> Option<&ClientFile> {
        self.client_files
            .get(key)
    }

    pub(crate) fn client_file_mut(&mut self, key: ClientFileKey) -> Option<&mut ClientFile> {
        self.client_files
            .get_mut(key)
    }

    pub(crate) fn client_file_key(&self, scope: FileScope, stream: i32) -> Option<ClientFileKey> {
        self.client_file_index
            .get(&(scope, stream))
            .copied()
    }

    pub(crate) fn client_file_keys(&self, scope: FileScope) -> impl Iterator<Item = ClientFileKey> + '_ {
        self.client_file_index
            .iter()
            .filter(move |((entry_scope, _), _)| *entry_scope == scope)
            .map(|(_, key)| *key)
    }

    pub(crate) fn client_file_keys_all(&self) -> impl Iterator<Item = ClientFileKey> + '_ {
        self.client_files
            .entries
            .keys()
    }

    /// Detaches the owner and its index before returning the allocation.
    /// Callbacks and `Drop` must run only after this method returns.
    pub(crate) fn remove_client_file(&mut self, key: ClientFileKey) -> Option<Box<ClientFile>> {
        let value = self
            .client_files
            .remove(key)?;
        self.client_file_index
            .retain(|_, indexed_key| *indexed_key != key);
        Some(value)
    }

    pub(crate) fn try_insert_format_job(
        &mut self,
        scope: FormatJobScope,
        tag: u32,
        command: Vec<u8>,
        value: Box<FormatJob>,
    ) -> Result<FormatJobKey, Box<FormatJob>> {
        if self
            .format_job_index
            .keys()
            .any(|(entry_scope, entry_tag, entry_command)| {
                *entry_scope == scope && *entry_tag == tag && entry_command == &command
            })
        {
            return Err(value);
        }
        let key = self
            .format_jobs
            .try_insert(value)?;
        self.format_job_index
            .insert((scope, tag, command), key);
        Ok(key)
    }

    pub(crate) fn format_job(&self, key: FormatJobKey) -> Option<&FormatJob> {
        self.format_jobs
            .get(key)
    }

    pub(crate) fn format_job_mut(&mut self, key: FormatJobKey) -> Option<&mut FormatJob> {
        self.format_jobs
            .get_mut(key)
    }

    pub(crate) fn format_job_key(
        &self,
        scope: FormatJobScope,
        tag: u32,
        command: &[u8],
    ) -> Option<FormatJobKey> {
        self.format_job_index
            .iter()
            .find(|((entry_scope, entry_tag, entry_command), _)| {
                *entry_scope == scope && *entry_tag == tag && entry_command.as_slice() == command
            })
            .map(|(_, key)| *key)
    }

    pub(crate) fn format_job_keys(&self, scope: FormatJobScope) -> impl Iterator<Item = FormatJobKey> + '_ {
        self.format_job_index
            .iter()
            .filter(move |((entry_scope, _, _), _)| *entry_scope == scope)
            .map(|(_, key)| *key)
    }

    pub(crate) fn format_job_keys_all(&self) -> impl Iterator<Item = FormatJobKey> + '_ {
        self.format_jobs
            .entries
            .keys()
    }

    /// Retires cache lookup while keeping the owner alive for its job close callback.
    pub(crate) fn detach_format_job_index(&mut self, key: FormatJobKey) {
        self.format_job_index
            .retain(|_, indexed_key| *indexed_key != key);
    }

    /// Detaches the owner and its byte-keyed index before returning the allocation.
    /// Callbacks and `Drop` must run only after this method returns.
    pub(crate) fn remove_format_job(&mut self, key: FormatJobKey) -> Option<Box<FormatJob>> {
        let value = self
            .format_jobs
            .remove(key)?;
        self.detach_format_job_index(key);
        Some(value)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::mem::size_of;
    use std::rc::Rc;

    use super::*;
    use crate::format::format_job_registry_fixture as format_job_fixture;

    model_key!(FixtureKey);

    #[derive(Debug)]
    struct Fixture {
        drops: Rc<Cell<usize>>,
    }

    extern "C" fn accept_nullable_model_keys(
        _session: Option<SessionKey>,
        _window: Option<WindowKey>,
        _pane: Option<PaneKey>,
        _winlink: Option<WinLinkKey>,
        _client: Option<ClientKey>,
        _monitor: Option<MonitorKey>,
        _run_shell: Option<RunShellKey>,
        _client_file: Option<ClientFileKey>,
        _format_job: Option<FormatJobKey>,
    ) {
    }

    #[test]
    fn model_keys_have_ffi_safe_nullable_word_representation() {
        assert_eq!(size_of::<SessionKey>(), size_of::<u64>());
        assert_eq!(size_of::<Option<SessionKey>>(), size_of::<u64>());
        assert_eq!(size_of::<Option<WinLinkKey>>(), size_of::<u64>());
        assert_eq!(size_of::<Option<MonitorKey>>(), size_of::<u64>());
        assert_eq!(size_of::<Option<RunShellKey>>(), size_of::<u64>());
        assert_eq!(size_of::<Option<ClientFileKey>>(), size_of::<u64>());
        assert_eq!(size_of::<Option<FormatJobKey>>(), size_of::<u64>());
        let _ffi_shape = accept_nullable_model_keys;
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            self.drops
                .set(
                    self.drops
                        .get()
                        + 1,
                );
        }
    }

    fn client(slot: u32) -> ClientKey {
        ClientKey::from_parts(slot, 1).expect("test client key is nonzero")
    }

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
    fn owner_slots_reuse_generation_and_keep_box_addresses_stable() {
        let drops = Rc::new(Cell::new(0));
        let mut owners = Owners::<FixtureKey, Fixture>::default();
        let first = owners
            .try_insert(Box::new(Fixture {
                drops: drops.clone(),
            }))
            .expect("first fixture insertion failed");
        let first_address = owners
            .get(first)
            .unwrap() as *const Fixture;

        for _ in 0..128 {
            owners
                .try_insert(Box::new(Fixture {
                    drops: drops.clone(),
                }))
                .expect("fixture insertion failed");
        }
        assert_eq!(
            owners
                .get(first)
                .unwrap() as *const Fixture,
            first_address
        );

        drop(
            owners
                .remove(first)
                .expect("fixture removal failed"),
        );
        let reused = owners
            .try_insert(Box::new(Fixture {
                drops: drops.clone(),
            }))
            .expect("fixture reinsertion failed");
        assert_eq!(reused.slot(), first.slot());
        assert_eq!(reused.generation(), first.generation() + 1);
        assert!(
            owners
                .get(first)
                .is_none()
        );
        assert!(
            owners
                .get(reused)
                .is_some()
        );

        drop(owners);
        assert_eq!(drops.get(), 130);
    }

    #[test]
    fn pins_keep_owner_storage_until_the_last_release() {
        let drops = Rc::new(Cell::new(0));
        let mut owners = PinnedOwners::<FixtureKey, Fixture>::default();
        let key = owners
            .try_insert(Box::new(Fixture {
                drops: drops.clone(),
            }))
            .expect("pinned fixture insertion failed");

        assert_eq!(owners.pins(key), Some(1));
        assert_eq!(owners.pin(key), Ok(2));
        assert!(
            owners
                .remove_unpinned(key)
                .is_none()
        );
        assert_eq!(owners.unpin(key), Ok(1));
        assert_eq!(owners.unpin(key), Ok(0));

        let owner = owners
            .remove_unpinned(key)
            .expect("unpinned fixture was not removed");
        assert_eq!(drops.get(), 0);
        drop(owner);
        assert_eq!(drops.get(), 1);
        assert_eq!(owners.pins(key), None);
        assert_eq!(owners.pin(key), Err(WindowUseError::Missing));
    }

    #[test]
    fn client_snapshot_keeps_accept_order_and_rechecks_membership() {
        let mut registry = ModelRegistry::new();
        let first = registry
            .try_insert_client(Box::new(Client::empty()))
            .unwrap_or_else(|_| panic!("first client insertion failed"));
        let removed = registry
            .try_insert_client(Box::new(Client::empty()))
            .unwrap_or_else(|_| panic!("second client insertion failed"));
        let third = registry
            .try_insert_client(Box::new(Client::empty()))
            .unwrap_or_else(|_| panic!("third client insertion failed"));
        let snapshot = registry.client_keys();
        let mut visited = Vec::new();

        for key in snapshot {
            if key == first {
                assert!(registry.detach_client(removed));
            }
            if registry
                .active_client(key)
                .is_some()
            {
                visited.push(key);
            }
        }

        assert_eq!(visited, vec![first, third]);
        assert_eq!(registry.client_pins(removed), Some(1));
    }

    #[test]
    fn shared_links_and_pins_block_removal_until_released() {
        let drops = Rc::new(Cell::new(0));
        let mut windows = WindowOwners::<FixtureKey, Fixture>::default();
        let key = windows
            .try_insert(Box::new(Fixture {
                drops: drops.clone(),
            }))
            .expect("window fixture insertion failed");

        assert_eq!(windows.retain_link(key), Ok(1));
        assert_eq!(windows.retain_link(key), Ok(2));
        assert_eq!(windows.pin(key), Ok(1));
        assert_eq!(
            windows
                .remove(key)
                .err(),
            Some(WindowRemoveError::InUse(WindowUsage {
                links: 2,
                pins: 1
            }))
        );
        assert_eq!(drops.get(), 0);

        assert_eq!(windows.release_link(key), Ok(1));
        assert!(matches!(
            windows.remove(key),
            Err(WindowRemoveError::InUse(WindowUsage {
                links: 1,
                pins: 1
            }))
        ));
        assert_eq!(windows.release_link(key), Ok(0));
        assert_eq!(windows.unpin(key), Ok(0));

        let value = windows
            .remove(key)
            .expect("unused window was not removed");
        assert_eq!(drops.get(), 0);
        drop(value);
        assert_eq!(drops.get(), 1);
        assert_eq!(
            windows
                .remove(key)
                .err(),
            Some(WindowRemoveError::Missing)
        );
    }

    #[test]
    fn format_jobs_use_owned_byte_indexes_and_reject_stale_keys() {
        let owner = Box::new(crate::app::core::CoreState::new());
        let core = owner.handle();
        let mut registry = ModelRegistry::new();
        let role_command = vec![b'p', 0xff, b'q'];
        let client_command = vec![0xfe, b'x'];
        let role = registry
            .try_insert_format_job(FormatJobScope::Role, 7, role_command.clone(), format_job_fixture(core))
            .unwrap_or_else(|_| panic!("role format job insertion failed"));
        let client_scope = FormatJobScope::Client(client(1));
        let client_job = registry
            .try_insert_format_job(client_scope, 7, client_command.clone(), format_job_fixture(core))
            .unwrap_or_else(|_| panic!("client format job insertion failed"));

        assert_eq!(registry.format_job_key(FormatJobScope::Role, 7, &role_command), Some(role));
        assert_eq!(registry.format_job_key(client_scope, 7, &client_command), Some(client_job));
        assert_eq!(
            registry
                .format_job_keys(FormatJobScope::Role)
                .collect::<Vec<_>>(),
            vec![role]
        );
        assert!(
            registry
                .try_insert_format_job(FormatJobScope::Role, 7, role_command.clone(), format_job_fixture(core),)
                .is_err(),
            "duplicate byte index was accepted"
        );

        drop(
            registry
                .remove_format_job(role)
                .expect("format job removal failed"),
        );
        let replacement = registry
            .try_insert_format_job(FormatJobScope::Role, 7, role_command.clone(), format_job_fixture(core))
            .unwrap_or_else(|_| panic!("replacement format job insertion failed"));
        assert_eq!(replacement.slot(), role.slot());
        assert_eq!(replacement.generation(), role.generation() + 1);
        assert!(
            registry
                .format_job(role)
                .is_none()
        );
        assert!(
            registry
                .format_job_mut(role)
                .is_none()
        );
        assert_eq!(registry.format_job_key(FormatJobScope::Role, 7, &role_command), Some(replacement));
    }

    #[test]
    fn retiring_format_owner_survives_cache_replacement() {
        let owner = Box::new(crate::app::core::CoreState::new());
        let core = owner.handle();
        let mut registry = ModelRegistry::new();
        let command = vec![b'x', 0xff];
        let old = registry
            .try_insert_format_job(FormatJobScope::Role, 9, command.clone(), format_job_fixture(core))
            .unwrap_or_else(|_| panic!("format job insertion failed"));
        let address = registry
            .format_job(old)
            .unwrap() as *const FormatJob;

        registry.detach_format_job_index(old);
        assert!(
            registry
                .format_job_key(FormatJobScope::Role, 9, &command)
                .is_none()
        );
        assert_eq!(
            registry
                .format_job_keys(FormatJobScope::Role)
                .count(),
            0
        );
        assert_eq!(
            registry
                .format_job(old)
                .unwrap() as *const FormatJob,
            address
        );

        let replacement = registry
            .try_insert_format_job(FormatJobScope::Role, 9, command.clone(), format_job_fixture(core))
            .unwrap_or_else(|_| panic!("replacement insertion failed"));
        assert_ne!(old, replacement);
        drop(
            registry
                .remove_format_job(old)
                .expect("retiring owner disappeared"),
        );
        assert_eq!(registry.format_job_key(FormatJobScope::Role, 9, &command), Some(replacement));
        assert!(
            registry
                .format_job(replacement)
                .is_some()
        );
    }
}
