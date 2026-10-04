use super::callbacks::*;
use super::*;

/// Owns one format evaluation's targets and caller-provided entries.
pub struct FormatTree<'core> {
    context: FormatContext,
    r#type: FormatTargetKind,
    target_client: Option<ClientKey>,
    core: &'core CoreState,
    session: Option<SessionKey>,
    winlink: Option<WinLinkKey>,
    window: Option<WindowKey>,
    pane: Option<PaneKey>,
    paste_buffer: Option<PasteBuffer>,
    item: Option<QueueItemId>,
    job_client: Option<ClientKey>,
    flags: FormatFlags,
    tag: FormatTag,
    m: MouseEvent,
    /// Caller entries remain sorted by raw key bytes through the tree's methods.
    entries: Vec<FormatEntry>,
}

impl<'core> FormatTree<'core> {
    /// Expands one format using explicit role and target identities, with normal job semantics.
    pub(crate) fn expand_single(
        core: &'core CoreState,
        item: impl Into<FormatQueueItem>,
        format: &[u8],
        client: Option<ClientKey>,
        session: Option<SessionKey>,
        winlink: Option<WinLinkKey>,
        pane: Option<PaneKey>,
    ) -> BString {
        Self::new_with_defaults(core, item, client, session, winlink, pane).expand(format)
    }

    /// Whether this tree can schedule jobs or only expand values.
    pub(super) fn context(&self) -> FormatContext {
        self.context
    }
    /// The explicit target kind before missing related targets were defaulted.
    pub(super) fn target_kind(&self) -> FormatTargetKind {
        self.r#type
    }
    /// Client used for builtin target reads.
    pub(super) fn target_client_key(&self) -> Option<ClientKey> {
        self.target_client
    }
    /// Session selected for this expansion.
    pub(super) fn session_key(&self) -> Option<SessionKey> {
        self.session
    }
    /// Session-specific window link selected for this expansion.
    pub(super) fn winlink_key(&self) -> Option<WinLinkKey> {
        self.winlink
    }
    /// Window storage selected for this expansion.
    pub(super) fn window_key(&self) -> Option<WindowKey> {
        self.window
    }
    /// Pane selected for this expansion.
    pub(super) fn pane_key(&self) -> Option<PaneKey> {
        self.pane
    }
    /// The retained paste buffer snapshot, without another copy.
    pub(super) fn paste_buffer(&self) -> Option<&PasteBuffer> {
        self.paste_buffer
            .as_ref()
    }
    /// Queue item receiving verbose expansion output.
    pub(super) fn queue_item(&self) -> Option<QueueItemId> {
        self.item
    }
    /// Client owning this tree's job cache scope.
    pub(super) fn job_client_key(&self) -> Option<ClientKey> {
        self.job_client
    }
    /// Tree-level expansion and logging flags.
    pub(super) fn flags(&self) -> FormatFlags {
        self.flags
    }
    /// Cache tag inherited by jobs expanded from this tree.
    pub(super) fn tag(&self) -> FormatTag {
        self.tag
    }
    /// Mouse event inherited from the queue item.
    pub(super) fn mouse(&self) -> &MouseEvent {
        &self.m
    }

    /// Whether a caller entry exists, even if its value has not yet been resolved.
    pub(super) fn has_entry(&self, key: &[u8]) -> bool {
        format_entry_position(&self.entries, key).is_ok()
    }

    /// Installs `key` with a value assembled by `build`.
    pub(crate) fn add(&mut self, key: &[u8], build: impl FnOnce(&mut ByteWriter)) {
        let value = composed_value(build);
        self.set_entry(key, Some(value), 0, None);
    }

    /// Installs an owned byte value, preserving C's first-NUL boundary.
    pub(crate) fn add_owned(&mut self, key: &[u8], value: BString) {
        let value = owned_format_value(value.into());
        self.set_entry(key, Some(value), 0, None);
    }

    /// Installs a timestamp that is formatted only when it is read.
    pub(crate) fn add_time(&mut self, key: &[u8], seconds: i64) {
        self.set_entry(key, None, seconds, None);
    }

    /// Installs a value produced on its first read.
    pub(crate) fn add_callback(&mut self, key: &[u8], callback: StringCallback) {
        self.set_entry(key, None, 0, Some(callback));
    }

    /// Returns an owned copy of a caller-added entry, resolving it if needed.
    pub(crate) fn get(&mut self, key: &[u8]) -> Option<BString> {
        let key = BString::from(c_string_bytes(key));
        let Ok(index) = format_entry_position(&self.entries, &key) else {
            return None;
        };
        let time = self.entries[index].time();
        if time != 0 {
            return Some(seconds_value(time));
        }
        self.resolve_entry(&key);
        let Ok(index) = format_entry_position(&self.entries, &key) else {
            return None;
        };
        self.entries[index]
            .value()
            .cloned()
    }

    fn set_entry(&mut self, key: &[u8], value: Option<BString>, time: i64, callback: Option<StringCallback>) {
        let entry = FormatEntry::new(key, value, time, callback);
        match format_entry_position(
            &self.entries,
            entry
                .key()
                .as_slice(),
        ) {
            Ok(index) => self.entries[index] = entry,
            Err(index) => {
                self.entries
                    .insert(index, entry);
            }
        }
    }

    /// Computes and caches a lazy entry without borrowing it across the callback.
    pub(super) fn resolve_entry(&mut self, key: &[u8]) {
        let callback = {
            let Ok(index) = format_entry_position(&self.entries, key) else {
                return;
            };
            let Some(callback) = self.entries[index].pending_callback() else {
                return;
            };
            callback
        };
        let key = BString::from(key);
        let value = callback(self);
        if let Ok(index) = format_entry_position(&self.entries, &key) {
            self.entries[index].cache(value);
        }
    }

    /// Records the loop position without changing the child expansion context.
    pub(super) fn add_loop_position(&mut self, index: usize, count: usize) {
        self.add(b"loop_index", |message| write!(message, "{index}"));
        self.add(b"loop_last_flag", |message| write!(message, "{}", i32::from(index + 1 == count)));
    }

    /// Adds the adjacent window's index, active flag and user option snapshot.
    pub(super) fn add_window_neighbour(
        &mut self,
        winlink: WinLinkKey,
        current: Option<WinLinkKey>,
        prefix: &[u8],
    ) {
        let metadata = self
            .core()
            .with_registry(|registry| {
                let link = registry.winlink(winlink)?;
                Some((link.index(), link.window_key()?))
            });
        let Some((index, window)) = metadata else {
            return;
        };
        let mut key = Vec::with_capacity(prefix.len() + b"_window_index".len());
        key.extend_from_slice(prefix);
        key.extend_from_slice(b"_window_index");
        self.add(&key, |message| write!(message, "{}", index as u32));
        key.truncate(prefix.len());
        key.extend_from_slice(b"_window_active");
        self.add(&key, |message| write!(message, "{}", i32::from(current == Some(winlink))));
        let options = self
            .with_model(Some(window), ModelRegistry::window_storage, |window| {
                let mut snapshot = Vec::new();
                for entry in window
                    .options()
                    .entries()
                {
                    if entry
                        .name()
                        .first()
                        == Some(&b'@')
                    {
                        snapshot.push((
                            BString::from(entry.name()),
                            entry.to_bytes(
                                self.core()
                                    .utf8(),
                                None,
                                true,
                            ),
                        ));
                    }
                }
                snapshot
            })
            .unwrap_or_default();
        for (name, value) in options {
            key.clear();
            key.extend_from_slice(prefix);
            key.push(b'_');
            key.extend_from_slice(&name);
            self.add_owned(&key, value);
        }
    }

    /// Expands raw format bytes and owns the resulting bytes.
    pub fn expand(&mut self, format: &[u8]) -> BString {
        Expander::new(self, ExpandFlags::empty()).expand_bytes(format)
    }

    /// Expands raw format bytes after applying strftime substitutions.
    pub fn expand_time(&mut self, format: &[u8]) -> BString {
        Expander::new(self, ExpandFlags::TIME).expand_bytes(format)
    }

    pub(crate) fn add_mode_defaults(&mut self, mode: crate::mux::window::ModeId) {
        self.core
            .modes()
            .with_mode(mode, |mode| mode.formats(self));
    }

    pub(crate) fn core(&self) -> &'core CoreState {
        self.core
    }

    pub(super) fn with_model<K, T, R>(
        &self,
        key: Option<K>,
        find: impl FnOnce(&ModelRegistry, K) -> Option<&T>,
        read: impl FnOnce(&T) -> R,
    ) -> Option<R> {
        let key = key?;
        self.core()
            .with_registry(|registry| find(registry, key).map(read))
    }

    /// Reads target fields under a shared registry borrow. Do not re-enter the
    /// registry or perform effects here; copy inputs out before doing either.
    pub(crate) fn with_session<R>(&self, read: impl FnOnce(&Session) -> R) -> Option<R> {
        self.with_model(self.session, ModelRegistry::session, read)
    }

    pub(crate) fn with_winlink<R>(&self, read: impl FnOnce(&WinLink) -> R) -> Option<R> {
        self.with_model(self.winlink, ModelRegistry::winlink, read)
    }

    pub(crate) fn with_window<R>(&self, read: impl FnOnce(&Window) -> R) -> Option<R> {
        self.with_model(self.window, ModelRegistry::window_storage, read)
    }

    pub(crate) fn with_pane<R>(&self, read: impl FnOnce(&Pane) -> R) -> Option<R> {
        self.with_model(self.pane, ModelRegistry::pane, read)
    }

    pub(super) fn with_target_client<R>(&self, read: impl FnOnce(&Client) -> R) -> Option<R> {
        self.with_model(self.target_client, ModelRegistry::client, read)
    }

    /// Records the target window without retaining its address.
    pub fn set_window(&mut self, window: Option<&Window>) {
        self.window = window.and_then(Window::key);
    }

    /// Records the target pane without retaining its address.
    pub fn set_pane(&mut self, pane: Option<&Pane>) {
        self.pane = pane.and_then(Pane::key);
    }

    pub(super) fn is_logging(&self) -> bool {
        log_get_level() != 0
            || self
                .flags
                .contains(FormatFlags::VERBOSE)
    }
}

impl FormatTree<'_> {
    /// Resolved caller-added values in raw key order.
    pub(crate) fn resolved_entries(&self) -> impl Iterator<Item = (&BString, &BString)> {
        self.entries
            .iter()
            .filter_map(|entry| {
                entry
                    .value()
                    .map(|value| (entry.key(), value))
            })
    }

    /// Copies resolved caller-added values without evaluating other producers.
    pub(crate) fn merge(&mut self, from: &FormatTree) {
        for (key, value) in from.resolved_entries() {
            self.add_owned(key.as_slice(), value.clone());
        }
    }

    /// Visits builtins followed by caller-added entries in raw byte order.
    pub(crate) fn each(&mut self, mut visit: impl FnMut(&BStr, Option<&BStr>)) {
        for &entry in &FORMAT_TABLE {
            // Copy the row so neither table nor entry borrows cross the callback.
            let key = entry.key;
            let callback = entry.callback;
            let produced = callback.produce(self);
            if let Some(value) = produced {
                visit(BStr::new(key), Some(BStr::new(value.as_slice())));
            }
        }

        let mut at = 0;
        while at
            < self
                .entries
                .len()
        {
            let key = self.entries[at]
                .key()
                .clone();
            let time = self.entries[at].time();
            let value = if time != 0 {
                Some(seconds_value(time))
            } else {
                self.resolve_entry(&key);
                let current = match format_entry_position(&self.entries, &key) {
                    Ok(current) => current,
                    Err(next) => {
                        at = next;
                        continue;
                    }
                };
                self.entries[current]
                    .value()
                    .cloned()
            };
            visit(
                BStr::new(key.as_slice()),
                value
                    .as_deref()
                    .map(BStr::new),
            );
            at = match format_entry_position(&self.entries, &key) {
                Ok(current) => current + 1,
                Err(next) => next,
            };
        }
    }
}

impl<'core> FormatTree<'core> {
    fn add_queue_item(&mut self, item: FormatQueueItem) {
        match item {
            FormatQueueItem::Id(item) => {
                let FormatContext::Jobs = self.context else {
                    crate::fatalx!("queue item format tree requires a core");
                };
                let queue = self
                    .core
                    .command_queues()
                    .item(item);
                self.m = queue
                    .input_event()
                    .1;
                queue.merge_formats(self);
            }
            FormatQueueItem::None => {}
        }
    }

    pub(super) fn create_child(&self, client: Option<ClientKey>, tag: FormatTag) -> FormatTree<'core> {
        let mut tree = FormatTree {
            context: self.context,
            r#type: FormatTargetKind::Unknown,
            target_client: None,
            core: self.core,
            session: None,
            winlink: None,
            window: None,
            pane: None,
            paste_buffer: None,
            item: self.item,
            job_client: client,
            flags: self.flags,
            tag,
            m: MouseEvent::default(),
            entries: Vec::new(),
        };
        if let Some(client) = client {
            self.core()
                .with_registry_mut(|registry| registry.pin_client(client))
                .unwrap_or_else(|_| crate::fatalx!("failed to pin format client"));
        }
        tree.add_queue_item(
            self.item
                .into(),
        );
        tree
    }

    pub(crate) fn log_debug(&mut self, prefix: &[u8]) {
        if log_get_level() == 0 {
            return;
        }
        self.each(|key, value| {
            let value = value.map_or(b"(null)".as_slice(), AsRef::as_ref);
            crate::log_debug!("{}: {}={}", LogBytes(prefix), LogBytes(key.as_ref()), LogBytes(value),);
        });
    }
}

impl Drop for FormatTree<'_> {
    fn drop(&mut self) {
        self.entries
            .clear();
        if let Some(client) = self.job_client {
            let core = self.core();
            let remaining = core
                .with_registry_mut(|registry| registry.unpin_client(client))
                .unwrap_or_else(|_| crate::fatalx!("failed to unpin format client"));
            if remaining == 0 {
                core.defer_free(crate::app::core::DeferredFree::Client(client));
            }
        }
    }
}

impl<'core> FormatTree<'core> {
    /// Builds a tree from registered identities, retaining its job client before any callback runs.
    pub(crate) fn new_for_keys(
        core: &'core CoreState,
        context: FormatContext,
        client: Option<ClientKey>,
        item: impl Into<FormatQueueItem>,
        tag: FormatTag,
        mut flags: FormatFlags,
    ) -> Box<Self> {
        let item = item.into();
        if matches!(context, FormatContext::NoJobs) {
            flags.insert(FormatFlags::NO_JOBS);
        }
        // Queue metadata requires Jobs context; NO_JOBS still suppresses job scheduling.
        let context = match item {
            FormatQueueItem::Id(_) => FormatContext::Jobs,
            FormatQueueItem::None => context,
        };
        let mut owner = Box::new(Self {
            context,
            r#type: FormatTargetKind::Unknown,
            target_client: None,
            core,
            session: None,
            winlink: None,
            window: None,
            pane: None,
            paste_buffer: None,
            item: match item {
                FormatQueueItem::Id(item) => Some(item),
                FormatQueueItem::None => None,
            },
            job_client: client,
            flags,
            tag,
            m: MouseEvent::default(),
            entries: Vec::new(),
        });
        if let Some(client) = client {
            core.with_registry_mut(|registry| registry.pin_client(client))
                .unwrap_or_else(|_| crate::fatalx!("failed to pin format client"));
        }
        owner.add_queue_item(item);
        owner
    }

    pub(crate) fn new(
        core: &'core CoreState,
        client: Option<ClientKey>,
        item: impl Into<FormatQueueItem>,
        tag: FormatTag,
        flags: FormatFlags,
    ) -> Box<Self> {
        Self::new_for_keys(core, FormatContext::Jobs, client, item, tag, flags)
    }

    pub(crate) fn new_no_jobs(
        core: &'core CoreState,
        client: Option<ClientKey>,
        item: impl Into<FormatQueueItem>,
        tag: FormatTag,
        flags: FormatFlags,
    ) -> Box<Self> {
        Self::new_for_keys(core, FormatContext::NoJobs, client, item, tag, flags)
    }

    fn new_defaults_with_context(
        core: &'core CoreState,
        context: FormatContext,
        item: FormatQueueItem,
        client: Option<ClientKey>,
        session: Option<SessionKey>,
        winlink: Option<WinLinkKey>,
        pane: Option<PaneKey>,
    ) -> Box<Self> {
        let tree_client = match item {
            FormatQueueItem::Id(item) => core
                .command_queues()
                .item(item)
                .client_key(),
            FormatQueueItem::None => None,
        };
        let mut tree =
            Self::new_for_keys(core, context, tree_client, item, FormatTag::None, FormatFlags::empty());
        tree.defaults(client, session, winlink, pane);
        tree
    }

    pub(crate) fn new_with_defaults(
        core: &'core CoreState,
        item: impl Into<FormatQueueItem>,
        client: Option<ClientKey>,
        session: Option<SessionKey>,
        winlink: Option<WinLinkKey>,
        pane: Option<PaneKey>,
    ) -> Box<Self> {
        Self::new_defaults_with_context(core, FormatContext::Jobs, item.into(), client, session, winlink, pane)
    }

    pub(crate) fn from_state(
        core: &'core CoreState,
        item: impl Into<FormatQueueItem>,
        client: Option<ClientKey>,
        state: &FindState,
    ) -> Box<Self> {
        Self::new_with_defaults(core, item, client, state.session_key(), state.winlink_key(), state.pane_key())
    }

    pub(crate) fn from_target(core: &'core CoreState, item: impl Into<FormatQueueItem>) -> Box<Self> {
        let item = item.into();
        match item {
            FormatQueueItem::Id(item) => {
                let (target_client, target) = core
                    .command_queues()
                    .item(item)
                    .target_keys();
                Self::from_state(core, item, target_client, &target)
            }
            FormatQueueItem::None => crate::fatalx!("target format requires a queue item"),
        }
    }

    /// Keeps the target diagnostics of the original constructors before resolving defaults.
    pub(crate) fn defaults(
        &mut self,
        client: Option<ClientKey>,
        session: Option<SessionKey>,
        winlink: Option<WinLinkKey>,
        pane: Option<PaneKey>,
    ) {
        if log_get_level() != 0 {
            let (client_name, session_id, window_index, pane_id, mismatch) = self
                .core()
                .with_registry(|registry| {
                    let client_object = client.and_then(|key| registry.client(key));
                    let session_object = session.and_then(|key| registry.session(key));
                    let client_name = client_object.and_then(|client| {
                        client
                            .assigned_name()
                            .map(BString::from)
                    });
                    let session_id = session_object.map(|session| {
                        session
                            .id()
                            .get()
                    });
                    let window_index = winlink
                        .and_then(|key| registry.winlink(key))
                        .map(WinLink::index);
                    let pane_id = pane
                        .and_then(|key| registry.pane(key))
                        .map(|pane| {
                            pane.id()
                                .get()
                        });
                    let mismatch = client_object.is_some()
                        && session_object.is_some()
                        && client_object.and_then(Client::session_key) != session;
                    (client_name, session_id, window_index, pane_id, mismatch)
                });
            if let Some(name) = client_name {
                crate::log_debug!("format_defaults: c={}", LogBytes(&name));
            } else {
                crate::log_debug!("format_defaults: c=none");
            }
            if let Some(id) = session_id {
                crate::log_debug!("format_defaults: s=${id}");
            } else {
                crate::log_debug!("format_defaults: s=none");
            }
            if let Some(index) = window_index {
                crate::log_debug!("format_defaults: wl={index}");
            } else {
                crate::log_debug!("format_defaults: wl=none");
            }
            if let Some(id) = pane_id {
                crate::log_debug!("format_defaults: wp=%{id}");
            } else {
                crate::log_debug!("format_defaults: wp=none");
            }
            if mismatch {
                crate::log_debug!("format_defaults: session does not match");
            }
        }
        self.defaults_by_key(client, session, winlink, pane);
    }

    /// Sets explicit target keys, then resolves missing related targets before invoking mode defaults.
    pub(crate) fn defaults_by_key(
        &mut self,
        client: Option<ClientKey>,
        session: Option<SessionKey>,
        winlink: Option<WinLinkKey>,
        pane: Option<PaneKey>,
    ) {
        self.r#type = if pane.is_some() {
            FormatTargetKind::Pane
        } else if winlink.is_some() {
            FormatTargetKind::Window
        } else if session.is_some() {
            FormatTargetKind::Session
        } else {
            FormatTargetKind::Unknown
        };
        let (session, winlink, pane, window, mode) = self
            .core()
            .with_registry(|registry| {
                let session = session.or_else(|| {
                    client
                        .and_then(|key| registry.client(key))
                        .and_then(Client::session_key)
                });
                let winlink = winlink.or_else(|| {
                    session
                        .and_then(|key| registry.session(key))
                        .and_then(Session::current_key)
                });
                let linked_window = winlink
                    .and_then(|key| registry.winlink(key))
                    .and_then(WinLink::window_key);
                let pane = pane.or_else(|| {
                    linked_window
                        .and_then(|key| registry.window_storage(key))
                        .and_then(Window::active_key)
                });
                let pane_object = pane.and_then(|key| registry.pane(key));
                let window = linked_window.or_else(|| pane_object.and_then(Pane::window_key));
                let mode = pane_object.and_then(Pane::current_mode_id);
                (session, winlink, pane, window, mode)
            });
        if client.is_some() {
            self.target_client = client;
        }
        if session.is_some() {
            self.session = session;
        }
        if winlink.is_some() {
            self.winlink = winlink;
        }
        if self
            .window
            .is_none()
        {
            self.window = window;
        }
        if pane.is_some() {
            self.pane = pane;
        }
        if let Some(mode) = mode {
            self.add_mode_defaults(mode);
        }
        if let Some(buffer) = paste_get_top(self.core()) {
            self.defaults_paste_buffer(&buffer);
        }
    }

    pub(crate) fn defaults_window(&mut self, window: Option<&Window>) {
        self.set_window(window);
    }

    pub(crate) fn defaults_paste_buffer(&mut self, buffer: &PasteBuffer) {
        self.paste_buffer = Some(buffer.clone());
    }
}

#[cfg(test)]
mod tests {
    mod timestamp_values {
        use super::*;
        use crate::app::server_client::test_support::{register_test_client, session};
        use jiff::Timestamp;

        /// Given production-set timestamps, when expanded, then builtins print seconds without fractions.
        #[test]
        fn activity_and_creation_print_only_whole_seconds() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let client = register_test_client(&core, b"times");
            let session = session(&core, b"times");
            let pane = crate::mux::window::test_support::pane(&core, crate::geometry::Size::default());
            core.with_registry_mut(|registry| {
                registry
                    .client_mut(client)
                    .unwrap()
                    .touch_activity(Timestamp::new(12345, 999_999_000).unwrap());
                registry
                    .session_mut(session)
                    .unwrap()
                    .record_creation_time(Timestamp::new(54321, 1_000).unwrap());
            });
            let mut tree = tree(&core);
            tree.defaults_by_key(Some(client), Some(session), None, Some(pane));
            let format = b"#{client_activity}|#{session_created}|#{window_activity}";

            // When / Then
            assert_eq!(tree.expand(format), b"12345|54321|", "an unset timestamp expands to empty bytes");

            // A fresh expansion reads the window's production activity sample, not a cached value.
            let seconds = core.with_registry_mut(|registry| {
                let window = registry
                    .pane(pane)
                    .unwrap()
                    .window_key()
                    .unwrap();
                let window = registry
                    .window_mut(window)
                    .unwrap();
                window.touch_activity();
                window
                    .activity_time()
                    .as_second()
            });
            let expected = format!("12345|54321|{seconds}");
            assert_eq!(tree.expand(format), expected.as_bytes());
        }
    }

    use super::*;
    use crate::format::test_support::{LazySource, arm_builtin_table, tree};

    type Reported = (Vec<u8>, Option<Vec<u8>>);
    static EMPTY_SOURCE: LazySource = LazySource::new(Some(b""));
    static EACH_SOURCE: LazySource = LazySource::new(Some(b"lazy value"));
    static MERGE_SOURCE: LazySource = LazySource::new(Some(b"never merged"));

    mod target_kind {
        use super::*;
        use crate::mux::session::fixtures::register_session;
        use crate::terminal::input::test_support::PaneFixture;

        /// Given related targets, when defaults fill missing targets, then only the explicit target selects format kind.
        #[test]
        fn explicit_targets_select_one_builtin_kind_before_defaults() {
            // Given
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let pane = fixture.pane();
            let window = core.with_registry(|registry| {
                let pane = registry
                    .pane(pane)
                    .unwrap();
                pane.window_key()
                    .unwrap()
            });
            let session = register_session(core, 7, b"format-kind", 0);
            let winlink = core
                .sessions()
                .attach(session, window, 4)
                .unwrap();
            core.with_registry_mut(|registry| {
                registry
                    .session_mut(session)
                    .unwrap()
                    .set_current_key(Some(winlink));
            });
            for (session, winlink, pane, expected) in [
                (None, None, None, b"0|0|0".as_slice()),
                (Some(session), None, None, b"1|0|0"),
                (Some(session), Some(winlink), None, b"0|1|0"),
                (Some(session), Some(winlink), Some(pane), b"0|0|1"),
                (None, None, Some(pane), b"0|0|1"),
            ] {
                let mut tree = tree(core);
                // When
                tree.defaults_by_key(None, session, winlink, pane);
                let result = tree.expand(b"#{session_format}|#{window_format}|#{pane_format}");
                // Then
                assert_eq!(result.as_slice(), expected, "targets {session:?} {winlink:?} {pane:?}");
            }
        }
    }

    mod model_fields {
        use super::*;
        use crate::geometry::Size;
        use crate::mux::session::fixtures::register_session;
        use crate::mux::window::{WinLinkFlags, WindowRegistryMut};

        /// Registers a named window without starting processes or applying global option defaults.
        fn register_window(core: &CoreState, name: &[u8]) -> WindowKey {
            let orders = (core.new_deadline_order(), core.new_deadline_order(), core.new_deadline_order());
            let mut window = Window::create(
                Size {
                    width: 93,
                    height: 27,
                },
                Size {
                    width: 8,
                    height: 16,
                },
                orders,
                Box::new(OptionStore::new(Some(crate::config::options::OptionScope::WINDOW))),
                Default::default(),
            );
            window.rename(BString::from(name));
            core.with_registry_mut(|registry| WindowRegistryMut::new(registry).create_window(Box::new(window)))
        }

        /// Given registered byte names and geometry, when defaults resolve related targets,
        /// then public IDs, dimensions, attachment counts and raw paths retain their bytes.
        #[test]
        fn related_targets_keep_identity_geometry_and_byte_names() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let session = register_session(&core, 7, b"session-\xff", 0);
            let window = register_window(&core, b"window-\xfe");
            let link = core
                .sessions()
                .attach(session, window, 4)
                .unwrap();
            core.with_registry_mut(|registry| {
                let session = registry
                    .session_mut(session)
                    .unwrap();
                session.set_current_key(Some(link));
                session.note_attached_client();
                session.note_attached_client();
                session.set_cwd(BString::from(b"/work/\xff"));
            });
            let mut tree = tree(&core);
            tree.defaults_by_key(None, Some(session), None, None);

            // When
            let format = concat!(
                "#{session_id}|#{session_name}|#{session_path}|#{session_attached}|#{session_many_attached}|",
                "#{window_id}|#{window_index}|#{window_name}|#{window_width}x#{window_height}|",
                "#{window_cell_width}x#{window_cell_height}",
            );
            let result = tree.expand(format.as_bytes());

            // Then
            assert_eq!(result, b"$7|session-\xff|/work/\xff|2|1|@0|4|window-\xfe|93x27|8x16", "{result:?}");
        }

        /// Given alerting links and a window history, when callbacks and window loops run,
        /// then index order, alert markers and the active branch remain distinct.
        #[test]
        fn alerts_history_and_window_loops_keep_link_order() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let session = register_session(&core, 7, b"session", 0);
            let first = register_window(&core, b"first-\xff");
            let second = register_window(&core, b"second-\xfe");
            let first_link = core
                .sessions()
                .attach(session, first, 2)
                .unwrap();
            let second_link = core
                .sessions()
                .attach(session, second, 9)
                .unwrap();
            core.with_registry_mut(|registry| {
                registry
                    .winlink_mut(first_link)
                    .unwrap()
                    .add_alerts(WinLinkFlags::ACTIVITY | WinLinkFlags::BELL);
                registry
                    .winlink_mut(second_link)
                    .unwrap()
                    .add_alerts(WinLinkFlags::SILENCE);
                let session = registry
                    .session_mut(session)
                    .unwrap();
                session.set_current_key(Some(second_link));
                session
                    .last_windows_mut()
                    .push(first_link);
            });
            let mut tree = tree(&core);
            tree.defaults_by_key(None, Some(session), None, None);

            // When / Then
            assert_eq!(
                tree.expand(b"#{session_alert}|#{session_alerts}|#{session_stack}|#{window_stack_index}"),
                b"#!~|2#!,9~|9,2|0"
            );
            assert_eq!(
                tree.expand(b"#{W:#{window_index}:#{window_name};,active:#{window_index};}"),
                b"2:first-\xff;active:9;"
            );
        }

        /// Given a session environment with raw bytes and a missing local value, when variables resolve,
        /// then local bytes win and missing values still fall back to the global environment.
        #[test]
        fn environment_lookup_keeps_local_bytes_and_global_fallback() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let session = register_session(&core, 7, b"session", 0);
            core.global_environment()
                .borrow_mut()
                .set(b"LOCAL", b"global", false);
            core.global_environment()
                .borrow_mut()
                .set(b"FALLBACK", b"fallback-\xfe", false);
            core.with_registry_mut(|registry| {
                let environment = registry
                    .session_mut(session)
                    .unwrap()
                    .environ_mut();
                environment.set(b"LOCAL", b"local-\xff", false);
                environment.clear(b"FALLBACK");
            });
            let mut tree = tree(&core);
            tree.defaults_by_key(None, Some(session), None, None);

            // When
            let result = tree.expand(b"#{LOCAL}|#{FALLBACK}|#{MISSING}");

            // Then
            assert_eq!(result, b"local-\xff|fallback-\xfe|", "{result:?}");
        }
    }

    mod construction {
        use super::*;
        use crate::mux::PaneId;

        /// Given all tree flags and a pane tag, when a child is built, then it inherits job suppression and identity.
        #[test]
        fn children_preserve_flags_tag_and_disabled_jobs() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let flags = FormatFlags::STATUS | FormatFlags::FORCE | FormatFlags::NO_JOBS | FormatFlags::VERBOSE;
            let tree = FormatTree::new(&core, None, None, FormatTag::Pane(PaneId::new(7)), flags);

            // When
            let mut child = tree.create_child(None, tree.tag());
            let output = child.expand(b"before#(printf should-not-run)after");

            // Then
            assert_eq!(tree.flags(), flags, "constructor lost flags");
            assert_eq!(child.flags(), tree.flags(), "child lost flags");
            assert_eq!(child.tag(), tree.tag(), "child lost cache identity");
            assert_eq!(output, b"beforeafter", "disabled job changed literal output");
            assert_eq!(
                core.with_registry(|registry| registry
                    .format_job_keys_all()
                    .count()),
                0
            );
        }
    }

    mod borrowed_root {
        use super::*;
        use std::rc::Rc;

        fn reentrant_value(tree: &mut FormatTree) -> Option<BString> {
            tree.core()
                .with_registry_mut(|registry| {
                    registry.allocate_session_id();
                });
            Some(BString::from(b"value-\xff"))
        }

        /// Given an explicit root with no installed role, when a lazy producer re-enters the registry,
        /// then the tree uses its borrowed root and caches the original bytes once.
        #[test]
        fn lazy_reentry_uses_the_borrowed_root_without_a_role() {
            // Given
            let core = crate::app::core::test_support::shared_core();
            let mut tree = FormatTree::new_no_jobs(&core, None, None, FormatTag::None, FormatFlags::empty());
            tree.add_callback(b"value", reentrant_value);

            // When
            let first = tree.expand(b"#{value}");
            let second = tree.expand(b"#{value}");

            // Then
            assert_eq!(first, b"value-\xff", "{first:?}");
            assert_eq!(second, first, "cached value changed");
            assert_eq!(core.with_registry(ModelRegistry::next_session_id), 1, "producer ran twice");
        }

        /// Given a queue item and a no-jobs constructor, when the tree is built,
        /// then queue access uses Jobs context while job expansion remains disabled.
        #[test]
        fn queue_items_keep_jobs_context_without_scheduling_jobs() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let executed = Rc::new(std::cell::Cell::new(false));
            let callback_executed = Rc::clone(&executed);
            let batch = crate::command::cmd_queue::QueueItemBatch::callback(b"format-test", move |_, _| {
                callback_executed.set(true);
                Ok(crate::command::cmd::CmdFlow::Normal)
            });
            let item = core
                .command_queues()
                .append(None, batch);

            // When
            let trees = [FormatTree::new_no_jobs(&core, None, item, FormatTag::None, FormatFlags::empty())];

            // Then
            for mut tree in trees {
                assert!(matches!(tree.context(), FormatContext::Jobs), "queue context is not Jobs");
                assert_eq!(tree.queue_item(), Some(item), "queue identity changed");
                assert!(
                    tree.flags()
                        .contains(FormatFlags::NO_JOBS),
                    "no-jobs flag was lost"
                );
                assert_eq!(tree.expand(b"#(printf should-not-run)"), b"", "job expansion was enabled");
            }
            assert_eq!(
                core.with_registry(|registry| registry
                    .format_job_keys_all()
                    .count()),
                0
            );
            assert!(!executed.get(), "format construction must not execute the queue");
            crate::command::cmd_queue::test_support::drain_global_queue(core);
            assert!(executed.get(), "teardown did not drain the callback");
        }
    }

    fn empty_source_cb(_tree: &mut FormatTree) -> Option<BString> {
        EMPTY_SOURCE.produce()
    }
    fn each_source_cb(_tree: &mut FormatTree) -> Option<BString> {
        EACH_SOURCE.produce()
    }
    fn merge_source_cb(_tree: &mut FormatTree) -> Option<BString> {
        MERGE_SOURCE.produce()
    }

    fn collect(tree: &mut FormatTree) -> Vec<Reported> {
        let mut collected = Vec::new();
        tree.each(|key, value| collected.push((key.to_vec(), value.map(|value| value.to_vec()))));
        collected
    }

    mod mouse_status {
        use super::*;
        use crate::app::server_client::test_support::register_test_client;

        /// Given a valid status mouse event, when startup changes, then coordinates appear only in a started tty.
        #[test]
        fn status_coordinates_require_startup_and_a_status_row() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let client = register_test_client(&core, b"mouse");
            let mut tree = tree(&core);
            tree.defaults_by_key(Some(client), None, None, None);
            tree.m = MouseEvent {
                valid: true,
                x: 7,
                y: 1,
                status_at: Some(0),
                status_lines: 2,
                ..MouseEvent::default()
            };
            let format = b"#{mouse_status_line}|#{mouse_x}|#{mouse_y}";

            // When / Then
            assert_eq!(tree.expand(format), b"||");
            core.with_registry_mut(|registry| {
                registry
                    .client_mut(client)
                    .unwrap()
                    .tty_mut()
                    .insert_flags(TtyFlags::STARTED)
            });
            assert_eq!(tree.expand(format), b"1|7|1");
            tree.m
                .y = 2;
            assert_eq!(tree.expand(format), b"||");
        }

        /// Given a bottom or wrapped status row, when expanded, then only positive signed rows yield coordinates.
        #[test]
        fn bottom_status_formats_do_not_treat_wrapped_rows_as_visible() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let client = register_test_client(&core, b"bottom-mouse");
            core.with_registry_mut(|registry| {
                let client = registry
                    .client_mut(client)
                    .unwrap();
                client
                    .tty_mut()
                    .insert_flags(TtyFlags::STARTED)
            });
            let mut tree = tree(&core);
            tree.defaults_by_key(Some(client), None, None, None);
            for (status_at, y, expected) in [
                (Some(22), 23, b"1|7|1".as_slice()),
                (Some(22), 21, b"||"),
                (None, u32::MAX, b"||"),
                (Some(u32::MAX - 2), u32::MAX, b"||"),
            ] {
                tree.m = MouseEvent {
                    valid: true,
                    x: 7,
                    y,
                    status_at,
                    status_lines: 2,
                    ..MouseEvent::default()
                };
                // When / Then
                assert_eq!(
                    tree.expand(b"#{mouse_status_line}|#{mouse_x}|#{mouse_y}"),
                    expected,
                    "status={status_at:?}, y={y}"
                );
            }
        }
    }

    #[test]
    fn merge_copies_only_resolved_values() {
        let core = crate::app::core::test_support::test_core();
        let mut from = tree(&core);
        from.add(b"copied\0", |message| message.bytes(b"yes\0"));
        from.add_callback(b"lazy\0", merge_source_cb);
        from.add_time(b"stamp\0", 99);
        from.add_time(b"zero\0", 0);
        let mut tree = tree(&core);
        tree.merge(&from);
        assert_eq!(
            tree.entries
                .len(),
            1
        );
        assert_eq!(
            tree.entries[0]
                .key()
                .as_slice(),
            b"copied"
        );
        assert_eq!(
            tree.entries[0]
                .value()
                .map(|value| value.as_slice()),
            Some(b"yes".as_slice())
        );
        assert_eq!(tree.entries[0].time(), 0);
        assert!(
            tree.entries[0]
                .pending_callback()
                .is_none()
        );
        assert_eq!(MERGE_SOURCE.calls(), 0);
        assert_eq!(
            from.entries
                .len(),
            4,
            "the source tree is only read by a merge"
        );
    }

    #[test]
    fn each_reports_the_builtin_table_before_the_tree_entries() {
        let core = arm_builtin_table();
        let mut tree = tree(&core);
        tree.add(b"host\0", |message| message.bytes(b"mine\0"));
        tree.add(b"zzz_own\0", |message| message.bytes(b"last\0"));
        tree.add_callback(b"aaa_lazy\0", each_source_cb);
        let collected = collect(&mut tree);
        let own = collected
            .iter()
            .position(|(key, _)| key == b"aaa_lazy")
            .expect("the tree's own segment must be reported");
        let builtin_host = collected
            .iter()
            .position(|(key, _)| key == b"host")
            .expect("the builtin table must be reported");
        assert!(builtin_host < own, "the builtin table comes before the tree's entries");
        assert_ne!(
            collected[builtin_host].1,
            Some(b"mine".to_vec()),
            "a tree entry must not replace the builtin value"
        );
        assert_eq!(
            collected[own..],
            [
                (b"aaa_lazy".to_vec(), Some(b"lazy value".to_vec())),
                (b"host".to_vec(), Some(b"mine".to_vec())),
                (b"zzz_own".to_vec(), Some(b"last".to_vec()))
            ]
        );
    }

    #[test]
    fn each_reports_a_valueless_entry_as_null() {
        let core = arm_builtin_table();
        let mut tree = tree(&core);
        tree.add_time(b"zzz_never\0", 0);
        tree.add_time(b"zzz_stamp\0", 4242);
        let collected = collect(&mut tree);
        let own = collected
            .iter()
            .position(|(key, _)| key == b"zzz_never")
            .expect("the tree's own segment must be reported");
        assert_eq!(
            collected[own..],
            [(b"zzz_never".to_vec(), None), (b"zzz_stamp".to_vec(), Some(b"4242".to_vec()))]
        );
    }

    #[test]
    fn an_empty_lazy_result_is_a_value_and_still_runs_once() {
        let core = arm_builtin_table();
        let mut tree = tree(&core);
        tree.add_callback(b"zzz_empty\0", empty_source_cb);
        let mut collected = collect(&mut tree);
        collected.extend(collect(&mut tree));
        assert_eq!(EMPTY_SOURCE.calls(), 1);
        let empty: Vec<_> = collected
            .iter()
            .filter(|(key, _)| key == b"zzz_empty")
            .collect();
        assert_eq!(
            empty,
            vec![&(b"zzz_empty".to_vec(), Some(Vec::new())), &(b"zzz_empty".to_vec(), Some(Vec::new()))]
        );
    }

    #[test]
    fn each_reports_a_zero_builtin_timestamp_as_zero() {
        let core = arm_builtin_table();
        assert_eq!(
            core.start_time()
                .as_second(),
            0,
            "no server has set the start time"
        );
        let mut tree = tree(&core);
        let collected = collect(&mut tree);
        assert!(
            collected.contains(&(b"start_time".to_vec(), Some(b"0".to_vec()))),
            "a zero builtin timestamp is reported, not skipped"
        );
    }

    #[test]
    fn a_builtin_that_answers_nothing_reports_only_the_tree_entry() {
        let core = arm_builtin_table();
        let mut tree = tree(&core);
        // No pane is attached, so `pane_title` is a builtin with no answer.
        tree.add(b"pane_title\0", |message| message.bytes(b"mine\0"));
        let collected = collect(&mut tree);
        let titles: Vec<_> = collected
            .iter()
            .filter(|(key, _)| key == b"pane_title")
            .collect();
        assert_eq!(
            titles,
            vec![&(b"pane_title".to_vec(), Some(b"mine".to_vec()))],
            "the builtin contributes nothing and the tree entry stands alone"
        );
    }

    #[test]
    fn an_ordinary_string_builtin_reports_its_value() {
        let core = arm_builtin_table();
        let mut tree = tree(&core);
        let collected = collect(&mut tree);
        assert!(
            collected.contains(&(
                b"socket_path".to_vec(),
                Some(
                    c"/nonexistent/soma-format-entry-tests"
                        .to_bytes()
                        .to_vec()
                )
            ))
        );
    }

    #[test]
    fn absent_targets_do_not_invoke_readers() {
        let core = crate::app::core::test_support::test_core();
        let tree = tree(&core);
        assert_eq!(tree.with_session(|_| panic!("absent session read")), None::<()>);
        assert_eq!(tree.with_winlink(|_| panic!("absent winlink read")), None::<()>);
        assert_eq!(tree.with_window(|_| panic!("absent window read")), None::<()>);
        assert_eq!(tree.with_pane(|_| panic!("absent pane read")), None::<()>);
        assert_eq!(tree.with_target_client(|_| panic!("absent client read")), None::<()>);
    }

    #[test]
    fn model_reads_release_the_registry_before_the_next_operation() {
        let core = crate::app::core::test_support::test_core();
        let tree = tree(&core);
        let before = tree.with_model(Some(()), |registry, ()| Some(registry), ModelRegistry::next_session_id);
        tree.core()
            .with_registry_mut(|registry| {
                registry.allocate_session_id();
            });
        let after = tree.with_model(Some(()), |registry, ()| Some(registry), ModelRegistry::next_session_id);
        assert_eq!(after, before.map(|id| id + 1));
    }

    #[test]
    fn builtin_timestamps_are_read_again_and_zero_remains_a_value() {
        let core = arm_builtin_table();
        let mut tree = tree(&core);
        let start_time = |tree: &mut FormatTree| {
            let entries = collect(tree);
            entries
                .into_iter()
                .find(|(key, _)| key == b"start_time")
                .expect("builtin timestamp missing")
                .1
        };
        assert_eq!(start_time(&mut tree), Some(b"0".to_vec()));
        tree.core()
            .set_start_time(jiff::Timestamp::from_second(42).unwrap());
        assert_eq!(start_time(&mut tree), Some(b"42".to_vec()));
        tree.core()
            .set_start_time(jiff::Timestamp::UNIX_EPOCH);
        assert_eq!(start_time(&mut tree), Some(b"0".to_vec()));
    }
}
