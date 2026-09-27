use std::collections::BTreeMap;
use std::ffi::{CStr, CString};
use std::num::NonZeroU64;
use std::ptr::NonNull;

use crate::app::file::client_file;
use crate::app::server_client::client;
use crate::command::cmd_run_shell::cmd_run_shell_data;
use crate::events::monitor::monitor_set;
use crate::format::format_job;
use crate::runtime::slots::{GenerationalKey, GenerationalSlots};

// WP8 source-compatibility name only. Remove it when the remaining model
// fields and call sites import CoreHandle directly.
pub(crate) use crate::app::core::CoreHandle as ModelHandle;

use super::session::{SessionGroup, session};
use super::window::{window, window_pane, winlink};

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

#[derive(Default)]
pub(crate) struct ModelRegistry {
    sessions: Owners<SessionKey, session>,
    groups: Owners<SessionGroupKey, SessionGroup>,
    group_names: BTreeMap<CString, SessionGroupKey>,
    windows: WindowOwners<WindowKey, window>,
    panes: Owners<PaneKey, window_pane>,
    winlinks: Owners<WinLinkKey, winlink>,
    clients: GenerationalSlots<ClientKey, NonNull<client>>,
    monitors: Owners<MonitorKey, monitor_set>,
    run_shells: Owners<RunShellKey, cmd_run_shell_data>,
    client_files: Owners<ClientFileKey, client_file>,
    client_file_index: BTreeMap<(FileScope, i32), ClientFileKey>,
    format_jobs: Owners<FormatJobKey, format_job>,
    format_job_index: BTreeMap<(FormatJobScope, u32, Vec<u8>), FormatJobKey>,
}

impl ModelRegistry {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn try_insert_session(&mut self, value: Box<session>) -> Result<SessionKey, Box<session>> {
        self.sessions
            .try_insert(value)
    }

    pub(crate) fn session(&self, key: SessionKey) -> Option<&session> {
        self.sessions
            .get(key)
    }

    pub(crate) fn session_mut(&mut self, key: SessionKey) -> Option<&mut session> {
        self.sessions
            .get_mut(key)
    }

    pub(crate) fn remove_session(&mut self, key: SessionKey) -> Option<Box<session>> {
        self.sessions
            .remove(key)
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

    pub(crate) fn group_key(&self, name: &CStr) -> Option<SessionGroupKey> {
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

    pub(crate) fn next_group(&self, name: &CStr) -> Option<SessionGroupKey> {
        use std::ops::Bound;
        self.group_names
            .range::<CStr, _>((Bound::Excluded(name), Bound::Unbounded))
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
                    .as_c_str(),
            );
        Some(value)
    }

    pub(crate) fn try_insert_window(&mut self, value: Box<window>) -> Result<WindowKey, Box<window>> {
        self.windows
            .try_insert(value)
    }

    pub(crate) fn window(&self, key: WindowKey) -> Option<&window> {
        self.windows
            .get(key)
            .filter(|window| !window.destroyed)
    }

    pub(crate) fn window_mut(&mut self, key: WindowKey) -> Option<&mut window> {
        self.windows
            .get_mut(key)
            .filter(|window| !window.destroyed)
    }

    /// Storage remains addressable to panes after public window identity is gone.
    pub(crate) fn window_storage(&self, key: WindowKey) -> Option<&window> {
        self.windows
            .get(key)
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
    ) -> Result<Option<Box<window>>, WindowRemoveError> {
        let window = self
            .windows
            .get(key)
            .ok_or(WindowRemoveError::Missing)?;
        if !window.destroyed
            || self
                .panes
                .entries
                .values()
                .any(|pane| pane.window == Some(key))
        {
            return Ok(None);
        }
        self.windows
            .remove(key)
            .map(Some)
    }

    pub(crate) fn try_insert_pane(&mut self, value: Box<window_pane>) -> Result<PaneKey, Box<window_pane>> {
        self.panes
            .try_insert(value)
    }

    pub(crate) fn pane(&self, key: PaneKey) -> Option<&window_pane> {
        self.panes
            .get(key)
    }

    pub(crate) fn pane_mut(&mut self, key: PaneKey) -> Option<&mut window_pane> {
        self.panes
            .get_mut(key)
    }

    pub(crate) fn remove_pane(&mut self, key: PaneKey) -> Option<Box<window_pane>> {
        self.panes
            .remove(key)
    }

    pub(crate) fn try_insert_winlink(&mut self, value: Box<winlink>) -> Result<WinLinkKey, Box<winlink>> {
        self.winlinks
            .try_insert(value)
    }

    pub(crate) fn winlink(&self, key: WinLinkKey) -> Option<&winlink> {
        self.winlinks
            .get(key)
    }

    pub(crate) fn remove_winlink(&mut self, key: WinLinkKey) -> Option<Box<winlink>> {
        self.winlinks
            .remove(key)
    }

    /// Snapshot stable owner addresses; callers must revalidate keys after callbacks.
    pub(crate) fn pane_pointers(&mut self) -> Vec<*mut window_pane> {
        self.panes
            .entries
            .values_mut()
            .map(|pane| &mut **pane as *mut window_pane)
            .collect()
    }

    /// The caller keeps the `Box<client>` alive and at a stable address until
    /// the returned key has been unregistered.
    pub(crate) unsafe fn try_register_client(
        &mut self,
        value: NonNull<client>,
    ) -> Result<ClientKey, NonNull<client>> {
        self.clients
            .try_insert(value)
    }

    pub(crate) fn client(&self, key: ClientKey) -> Option<NonNull<client>> {
        self.clients
            .get(key)
            .copied()
    }

    pub(crate) fn client_pointers(&self) -> Vec<*mut client> {
        self.clients
            .values()
            .map(|client| client.as_ptr())
            .collect()
    }

    pub(crate) fn unregister_client(&mut self, key: ClientKey) -> Option<NonNull<client>> {
        self.clients
            .remove(key)
    }

    pub(crate) fn try_insert_monitor(
        &mut self,
        value: Box<monitor_set>,
    ) -> Result<MonitorKey, Box<monitor_set>> {
        self.monitors
            .try_insert(value)
    }

    pub(crate) fn monitor_mut(&mut self, key: MonitorKey) -> Option<&mut monitor_set> {
        self.monitors
            .get_mut(key)
    }

    pub(crate) fn remove_monitor(&mut self, key: MonitorKey) -> Option<Box<monitor_set>> {
        self.monitors
            .remove(key)
    }

    pub(crate) fn try_insert_run_shell(
        &mut self,
        value: Box<cmd_run_shell_data>,
    ) -> Result<RunShellKey, Box<cmd_run_shell_data>> {
        self.run_shells
            .try_insert(value)
    }

    pub(crate) fn run_shell_mut(&mut self, key: RunShellKey) -> Option<&mut cmd_run_shell_data> {
        self.run_shells
            .get_mut(key)
    }

    pub(crate) fn remove_run_shell(&mut self, key: RunShellKey) -> Option<Box<cmd_run_shell_data>> {
        self.run_shells
            .remove(key)
    }

    pub(crate) fn try_insert_client_file(
        &mut self,
        scope: FileScope,
        stream: i32,
        value: Box<client_file>,
    ) -> Result<ClientFileKey, Box<client_file>> {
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

    pub(crate) fn client_file(&self, key: ClientFileKey) -> Option<&client_file> {
        self.client_files
            .get(key)
    }

    pub(crate) fn client_file_mut(&mut self, key: ClientFileKey) -> Option<&mut client_file> {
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
    pub(crate) fn remove_client_file(&mut self, key: ClientFileKey) -> Option<Box<client_file>> {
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
        value: Box<format_job>,
    ) -> Result<FormatJobKey, Box<format_job>> {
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

    pub(crate) fn format_job(&self, key: FormatJobKey) -> Option<&format_job> {
        self.format_jobs
            .get(key)
    }

    pub(crate) fn format_job_mut(&mut self, key: FormatJobKey) -> Option<&mut format_job> {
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
    pub(crate) fn remove_format_job(&mut self, key: FormatJobKey) -> Option<Box<format_job>> {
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

    unsafe extern "C" fn accept_nullable_model_keys(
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
            .unwrap() as *const format_job;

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
                .unwrap() as *const format_job,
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
