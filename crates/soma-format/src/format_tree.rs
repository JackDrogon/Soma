use std::rc::Rc;

use bstr::{BStr, BString};
use soma_buffer::paste_buffer::PasteBuffer;
use soma_client::client::Client;
use soma_config::options::option_owner::OptionOwner;
use soma_emulator::screen;
use soma_emulator::style_links::StyleHyperlinkStore;
use soma_kernel::colour::colour::{Colour, ThemeColour};
use soma_kernel::error::bytes::ByteWriter;
use soma_kernel::model_key::{ClientKey, PaneKey, SessionKey, WinLinkKey, WindowKey};
use soma_kernel::mouse::MouseEvent;
use soma_kernel::queue_item::QueueItemId;
use soma_kernel::target::ResolvedTarget;
use soma_kernel::theme::ClientTheme;
use soma_mux::model_registry::ModelRegistry;
use soma_mux::session::session::Session;
use soma_mux::window::pane::Pane;
use soma_mux::window::win_link::WinLink;
use soma_mux::window::window::Window;
use soma_platform::log::log_bytes::LogBytes;
use soma_platform::log::logger::log_get_level;
use soma_platform::text_diagnostics::LoggedCharacterTable;
use soma_queue::queue_item::QueueItem;
use soma_text::c_string::c_string_bytes;

use super::callbacks::format_table::FORMAT_TABLE;
use super::expander::{ExpandFlags, Expander};
use super::format_borrow::FormatBorrow;
use super::format_entry::{FormatEntry, StringCallback, format_entry_position, owned_format_value};
use super::jobs::cache_identity::FormatTag;
use super::jobs::format_job::format_lost_client;
use super::value::{composed_value, seconds_value};

/// Synchronous caller-owned output for `format_log1()`, borrowed no longer than the tree's live state.
pub(crate) type FormatDiagnostics<'a> = Rc<dyn Fn(QueueItemId, u32, &[u8]) + 'a>;

/// Owns one format evaluation's targets and caller-provided entries.
/// Mirrors tmux's `struct format_tree`; borrows concrete state and names targets by stable keys.
/// Names its job client without retaining it, keeps caller entries byte-sorted and caches lazy results locally.
pub struct FormatTree<'core> {
    context: FormatContext,
    r#type: FormatTargetKind,
    target_client: Option<ClientKey>,
    borrow: FormatBorrow<'core>,
    session: Option<SessionKey>,
    winlink: Option<WinLinkKey>,
    window: Option<WindowKey>,
    pane: Option<PaneKey>,
    paste_buffer: Option<PasteBuffer>,
    item: Option<QueueItemId>,
    job_client: Option<ClientKey>,
    flags: FormatFlags,
    diagnostics: Option<FormatDiagnostics<'core>>,
    tag: FormatTag,
    m: MouseEvent,
    /// Caller entries remain sorted by raw key bytes through the tree's methods.
    entries: Vec<FormatEntry>,
}

/// Target class exposed through the tree's `*_format` entries; unknown means no classified target.
/// This is metadata only and does not retain any registry object.
/// Mirrors tmux's `enum format_type`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FormatTargetKind {
    Unknown,
    Session,
    Window,
    Pane,
}

/// Related targets and transient mode admission, sampled together before installing defaults.
struct PaneDefaultTargets {
    session: Option<SessionKey>,
    winlink: Option<WinLinkKey>,
    pane: Option<PaneKey>,
    window: Option<WindowKey>,
    mode_active: bool,
}

/// Whether this tree may schedule format jobs; inherited by child trees during recursive expansion.
#[derive(Clone, Copy)]
pub enum FormatContext {
    /// Allows shell-job expansion subject to the tree's `NO_JOBS` flag.
    Jobs,
    /// Forces value-only expansion without scheduling shell jobs.
    NoJobs,
}

bitflags::bitflags! {
    /// How a format tree expands: status-line context, forced job refresh, no jobs, verbose logging.
    /// Mirrors the tree-level `FORMAT_*` flags in tmux's `format_create()` contract.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct FormatFlags: u8 {
        /// C `FORMAT_STATUS`: marks status-line evaluation so job completion can request a status redraw.
        const STATUS = 0x1;
        /// C `FORMAT_FORCE`: forces a shell-job refresh even when its cached command is unchanged.
        const FORCE = 0x2;
        /// C `FORMAT_NOJOBS`: suppresses shell-job expansion even in a job-capable context.
        const NO_JOBS = 0x4;
        /// C `FORMAT_VERBOSE`: emits expansion diagnostics through the tree's caller-provided sink.
        const VERBOSE = 0x8;
    }
}

/// A queue item supplied while building a format tree; live trees retain only
/// the stable ID, never the legacy address.
#[derive(Clone, Copy)]
pub enum FormatQueueItem {
    /// Builds without command-queue provenance, using only the caller's explicit defaults.
    None,
    /// Names a live queue item supplying target, client, mouse and format-entry defaults.
    Id(QueueItemId),
}

impl From<Option<QueueItemId>> for FormatQueueItem {
    /// Preserves whether a format has a command-queue origin without retaining a queue item.
    fn from(item: Option<QueueItemId>) -> Self {
        match item {
            Some(item) => Self::Id(item),
            None => Self::None,
        }
    }
}

impl From<QueueItemId> for FormatQueueItem {
    fn from(item: QueueItemId) -> Self {
        Self::Id(item)
    }
}

impl<'core> FormatTree<'core> {
    /// Expands a spawn cwd with normal queue defaults, retaining the tree through caller-side application.
    pub fn with_expanded_cwd(
        borrow: FormatBorrow<'core>,
        item: QueueItemId,
        client: Option<ClientKey>,
        session: Option<SessionKey>,
        template: &[u8],
        apply: impl FnOnce(BString) -> BString,
    ) -> BString {
        let mut tree = Self::new_with_defaults(borrow, item, client, session, None, None);
        let cwd = tree.expand(template);
        apply(cwd)
    }

    /// Expands a client title with its original job context and keeps the tree alive through application.
    pub fn with_client_title(
        borrow: FormatBorrow<'core>,
        client: ClientKey,
        template: &[u8],
        apply: impl FnOnce(BString),
    ) {
        let mut tree = Self::new(borrow, Some(client), None, FormatTag::None, FormatFlags::empty());
        tree.defaults(Some(client), None, None, None);
        let expanded = tree.expand_time(template);
        apply(expanded);
    }

    /// Resolves and applies theme formats using one no-jobs tree, after the caller's terminal-theme branch.
    pub fn update_client_theme_colours(borrow: FormatBorrow<'core>, key: ClientKey, option: i64) {
        let mut tree = Self::new_no_jobs(borrow, Some(key), None, FormatTag::None, FormatFlags::NO_JOBS);
        tree.defaults(Some(key), None, None, None);
        let (mut theme, background) = borrow.with_clients(|clients| {
            let client = clients
                .client(key)
                .expect("client is registered");
            (
                client.theme(),
                client
                    .tty()
                    .reported_colours()
                    .1,
            )
        });
        if theme == ClientTheme::THEME_UNKNOWN {
            theme = background.map_or(ClientTheme::THEME_UNKNOWN, Colour::background_theme);
        }
        if option == 2 {
            theme = ClientTheme::THEME_LIGHT;
        } else if option == 3 {
            theme = ClientTheme::THEME_DARK;
        }
        for colour in ThemeColour::ALL {
            Client::set_format_theme_colour(
                borrow
                    .clients()
                    .clients(),
                key,
                colour,
                Colour::Default,
            );
            let option_name = colour
                .option_name(theme)
                .as_bytes();
            let value = borrow
                .options(OptionOwner::Global)
                .string(option_name);
            let expanded = tree.expand(&value);
            // A theme colour cannot be defined as another theme colour.
            if let Ok(value) = Colour::try_from(expanded.as_slice())
                && !matches!(value, Colour::Theme(_))
            {
                Client::set_format_theme_colour(
                    borrow
                        .clients()
                        .clients(),
                    key,
                    colour,
                    value,
                );
            }
        }
    }

    /// Retires a lost client's job scope at the caller's existing teardown boundary.
    pub fn forget_client(access: FormatBorrow<'_>, client: ClientKey) {
        format_lost_client(access, client);
    }

    /// Expands one format using explicit role and target identities, with normal job semantics.
    pub fn expand_single(
        borrow: FormatBorrow<'core>,
        item: impl Into<FormatQueueItem>,
        format: &[u8],
        client: Option<ClientKey>,
        session: Option<SessionKey>,
        winlink: Option<WinLinkKey>,
        pane: Option<PaneKey>,
    ) -> BString {
        Self::new_with_defaults(borrow, item, client, session, winlink, pane).expand(format)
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
    /// Installs the caller's synchronous `format_log1()` output, inherited by child trees.
    pub fn set_diagnostics(&mut self, diagnostics: FormatDiagnostics<'core>) {
        self.diagnostics = Some(diagnostics);
    }
    /// The caller's `format_log1()` output, if this evaluation has a diagnostic sink.
    pub(super) fn diagnostics(&self) -> Option<&FormatDiagnostics<'core>> {
        self.diagnostics
            .as_ref()
    }
    /// Cache tag inherited by jobs expanded from this tree.
    pub(super) fn tag(&self) -> FormatTag {
        self.tag
    }
    /// Mouse event inherited from the queue item.
    pub(super) fn mouse(&self) -> &MouseEvent {
        &self.m
    }

    /// Installs queue mouse metadata before its resolved entries are merged.
    pub(crate) fn set_queue_mouse(&mut self, mouse: MouseEvent) {
        self.m = mouse;
    }

    /// Whether a caller entry exists, even if its value has not yet been resolved.
    pub(super) fn has_entry(&self, key: &[u8]) -> bool {
        format_entry_position(&self.entries, key).is_ok()
    }

    /// Installs `key` with a value assembled by `build`.
    /// Port of `format_add()`; invokes the builder once and completely replaces any prior producer or cache.
    pub fn add(&mut self, key: &[u8], build: impl FnOnce(&mut ByteWriter)) {
        let value = composed_value(build);
        self.set_entry(key, Some(value), 0, None);
    }

    /// Installs an owned byte value, preserving C's first-NUL boundary.
    /// Replaces any existing entry without invoking its old lazy callback.
    pub fn add_owned(&mut self, key: &[u8], value: BString) {
        let value = owned_format_value(value.into());
        self.set_entry(key, Some(value), 0, None);
    }

    /// Installs a timestamp that is formatted only when it is read.
    /// Port of `format_add_tv()` with whole Unix seconds; zero remains an entry without a readable value.
    pub fn add_time(&mut self, key: &[u8], seconds: i64) {
        self.set_entry(key, None, seconds, None);
    }

    /// Installs a value produced on its first read.
    /// Port of `format_add_cb()`; drops any prior value/cache without evaluating either producer.
    pub fn add_callback(&mut self, key: &[u8], callback: StringCallback) {
        self.set_entry(key, None, 0, Some(callback));
    }

    /// Returns an owned copy of a caller-added entry, resolving it if needed.
    /// Returns `None` for an absent or unresolved value, including a zero timestamp with no producer.
    /// Lazy callbacks may re-enter or reorder the tree, so the entry is looked up again afterwards.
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

    /// Inserts or completely replaces an entry's value and producer while preserving byte-key order.
    /// Copies the key only up to its first NUL and does not invoke the producer.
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
    /// Missing or already-cached entries are ignored; a `None` callback result caches as empty bytes.
    /// Re-lookup by owned key allows the callback to mutate the entry list before caching.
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
    /// Port of `format_add_window_neighbour()`; missing link metadata is ignored.
    /// Copies user option values under a shared borrow before installing them into this tree.
    pub(super) fn add_window_neighbour(
        &mut self,
        characters: &LoggedCharacterTable,
        winlink: WinLinkKey,
        current: Option<WinLinkKey>,
        prefix: &[u8],
    ) {
        let metadata = {
            let registry = self
                .borrow
                .mux()
                .mux()
                .borrow_registry();
            registry
                .winlink(winlink)
                .and_then(|link| Some((link.index(), link.window_key()?)))
        };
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
                        snapshot.push((BString::from(entry.name()), entry.to_bytes(characters, None, true)));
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
    /// Port of `format_expand()`; may resolve lazy callbacks, schedule jobs and emit diagnostics.
    pub fn expand(&mut self, format: &[u8]) -> BString {
        Expander::new(self, ExpandFlags::empty()).expand_bytes(format)
    }

    /// Expands raw format bytes after applying strftime substitutions.
    /// Port of `format_expand_time()`; retains normal callback, job and diagnostic side effects.
    pub fn expand_time(&mut self, format: &[u8]) -> BString {
        Expander::new(self, ExpandFlags::TIME).expand_bytes(format)
    }

    /// Adds current mode defaults after target installation, without model borrows across callbacks.
    pub(crate) fn add_pane_mode_defaults(&mut self, pane: PaneKey) {
        let borrow = self.borrow;
        let window = borrow.with_registry(|models| {
            models
                .pane(pane)
                .and_then(Pane::window_key)
        });
        let Some(window) = window else { return };
        let options = borrow.options(OptionOwner::Window(window));
        let start_time_seconds = borrow
            .start_time()
            .get()
            .as_second();
        borrow
            .presentation()
            .add_pane_mode_defaults(pane, options, start_time_seconds, self);
    }

    /// Installs window/active-pane targets, ending the model borrow before adding mode defaults.
    pub fn add_window_pane_defaults(&mut self, window: WindowKey) {
        // Step 1: install related model identities and sample current mode admission.
        let borrow = self.borrow;
        let (pane, mode_active) = borrow.with_registry(|models| {
            let window = models
                .window(window)
                .expect("rename window disappeared");
            let pane = models
                .pane(
                    window
                        .active_key()
                        .expect("rename window has no active pane"),
                )
                .expect("rename pane disappeared");
            self.defaults_window(Some(window));
            self.set_pane(Some(pane));
            let key = pane.model_key();
            let mode_active = borrow
                .presentation()
                .pane_mode_facts(models, key)
                .is_some_and(|facts| facts.active);
            (key, mode_active)
        });
        // Step 2: defaults may reenter either store, so run them only after the borrow ends.
        if mode_active {
            self.add_pane_mode_defaults(pane);
        }
    }

    /// Copies this tree's live state bundle without retaining any registry borrow.
    pub fn borrow(&self) -> FormatBorrow<'core> {
        self.borrow
    }

    /// Role-local hyperlink definitions shared by this tree and its children for their entire lifetime.
    pub fn style_links(&self) -> &'core StyleHyperlinkStore {
        self.borrow
            .style_links()
    }

    /// Reads a keyed model under a short shared registry borrow, returning `None` for a missing key or model.
    /// The reader must not re-enter the registry or perform effects; copy owned inputs out first.
    pub(super) fn with_model<K, T, R>(
        &self,
        key: Option<K>,
        find: impl FnOnce(&ModelRegistry, K) -> Option<&T>,
        read: impl FnOnce(&T) -> R,
    ) -> Option<R> {
        let key = key?;
        let registry = self
            .borrow
            .mux()
            .mux()
            .borrow_registry();
        find(&registry, key).map(read)
    }

    /// Reads target fields under a shared registry borrow. Do not re-enter the
    /// registry or perform effects here; copy inputs out before doing either.
    /// Returns `None` when the selected session is absent or no longer registered.
    pub(crate) fn with_session<R>(&self, read: impl FnOnce(&Session) -> R) -> Option<R> {
        self.with_model(self.session, ModelRegistry::session, read)
    }

    /// Reads the selected winlink under a shared registry borrow, or returns `None` if unavailable.
    /// The reader must not re-enter the registry, invoke callbacks or perform I/O.
    pub(crate) fn with_winlink<R>(&self, read: impl FnOnce(&WinLink) -> R) -> Option<R> {
        self.with_model(self.winlink, ModelRegistry::winlink, read)
    }

    /// Reads the selected window under a shared registry borrow, or returns `None` if unavailable.
    /// The reader must not re-enter the registry, invoke callbacks or perform I/O.
    pub(crate) fn with_window<R>(&self, read: impl FnOnce(&Window) -> R) -> Option<R> {
        self.with_model(self.window, ModelRegistry::window_storage, read)
    }

    /// Reads the selected pane under a shared registry borrow, or returns `None` if unavailable.
    /// The reader must not re-enter the registry, invoke callbacks or perform I/O.
    pub fn with_pane<R>(&self, read: impl FnOnce(&Pane) -> R) -> Option<R> {
        self.with_model(self.pane, ModelRegistry::pane, read)
    }

    /// Reads the selected pane's base independently of visible modes; callbacks must not re-enter stores.
    /// Missing model identities return `None`, while unregistered fixtures read an empty screen.
    pub(crate) fn with_base_screen<R>(&self, read: impl FnOnce(&screen::screen::Screen) -> R) -> Option<R> {
        self.borrow
            .with_base_screen(self.pane?, read)
    }

    /// Reads the target client, not the job owner, under a shared registry borrow.
    /// Returns `None` if unavailable; the reader must not re-enter the registry or perform effects.
    pub(super) fn with_target_client<R>(&self, read: impl FnOnce(&Client) -> R) -> Option<R> {
        let key = self.target_client_key()?;
        self.borrow
            .with_clients(|clients| {
                clients
                    .client(key)
                    .map(read)
            })
    }

    /// Reads the job owner, independently of the target client, under a short shared client borrow.
    /// Returns `None` if unavailable; the reader must not re-enter the client store or perform effects.
    pub(super) fn with_job_client<R>(&self, read: impl FnOnce(&Client) -> R) -> Option<R> {
        let key = self.job_client_key()?;
        self.borrow
            .with_clients(|clients| {
                clients
                    .client(key)
                    .map(read)
            })
    }

    /// Records the target window without retaining its address.
    pub fn set_window(&mut self, window: Option<&Window>) {
        self.window = window.and_then(Window::key);
    }

    /// Records the target pane without retaining its address.
    pub fn set_pane(&mut self, pane: Option<&Pane>) {
        self.pane = pane.and_then(Pane::key);
    }

    /// Enables expansion diagnostics for a nonzero process log level or this tree's verbose flag.
    pub(super) fn is_logging(&self) -> bool {
        log_get_level() != 0
            || self
                .flags
                .contains(FormatFlags::VERBOSE)
    }
    /// Resolved caller-added values in raw key order.
    pub fn resolved_entries(&self) -> impl Iterator<Item = (&BString, &BString)> {
        self.entries
            .iter()
            .filter_map(|entry| {
                entry
                    .value()
                    .map(|value| (entry.key(), value))
            })
    }

    /// Copies resolved caller-added values without evaluating other producers.
    /// Port of `format_merge()`; overwrites matching destination entries but omits unresolved callbacks and times.
    pub fn merge(&mut self, from: &FormatTree<'_>) {
        for (key, value) in from.resolved_entries() {
            self.add_owned(key.as_slice(), value.clone());
        }
    }

    /// Visits builtins followed by caller-added entries in raw byte order.
    /// Port of `format_each()`; computes builtins afresh and resolves caller callbacks without an entry borrow.
    /// Absent builtins are skipped, while an unresolved caller value is delivered as `None`.
    pub fn each(&mut self, mut visit: impl FnMut(&BStr, Option<&BStr>)) {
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
    /// Copies mouse metadata and resolved queue formats without executing queued commands.
    /// A supplied item must be live and this tree must have queue-capable `Jobs` context.
    fn add_queue_item(&mut self, item: FormatQueueItem) {
        match item {
            FormatQueueItem::Id(item) => {
                let FormatContext::Jobs = self.context else {
                    soma_platform::fatalx!("queue item format tree requires a core");
                };
                let store = self
                    .borrow
                    .queue_store();
                let mouse = store.with_item(item, |item| {
                    item.state()
                        .mouse_event()
                });
                self.set_queue_mouse(mouse);
                let formats = store.with_item(item, QueueItem::format_entries);
                for (key, value) in formats {
                    self.add_owned(&key, value);
                }
            }
            FormatQueueItem::None => {}
        }
    }

    /// Creates an un-targeted child sharing borrowed state, flags and queue origin, with a fresh entry cache.
    /// Records the supplied job client as a non-owning key before merging queue metadata.
    /// Loop callers add targets and row fields after construction, outside registry borrows.
    pub(super) fn create_child(&self, client: Option<ClientKey>, tag: FormatTag) -> FormatTree<'core> {
        let mut tree = FormatTree {
            context: self.context,
            r#type: FormatTargetKind::Unknown,
            target_client: None,
            borrow: self.borrow,
            session: None,
            winlink: None,
            window: None,
            pane: None,
            paste_buffer: None,
            item: self.item,
            job_client: client,
            flags: self.flags,
            diagnostics: self
                .diagnostics
                .clone(),
            tag,
            m: MouseEvent::default(),
            entries: Vec::new(),
        };
        tree.add_queue_item(
            self.item
                .into(),
        );
        tree
    }

    /// Dumps builtin and caller values only when debug logging is enabled.
    /// Iteration may resolve lazy callbacks before each value is logged; absent caller values print `(null)`.
    pub fn log_debug(&mut self, prefix: &[u8]) {
        if log_get_level() == 0 {
            return;
        }
        self.each(|key, value| {
            let value = value.map_or(b"(null)".as_slice(), AsRef::as_ref);
            soma_platform::log_debug!(
                "{}: {}={}",
                LogBytes::new(prefix),
                LogBytes::new(key.as_ref()),
                LogBytes::new(value),
            );
        });
    }
    /// Builds a tree from target identities, naming its job client without retaining it.
    /// Port of `format_create()`; a supplied queue item must be live. `NoJobs` sets the suppression flag,
    /// while an item still selects queue-capable context.
    pub fn new_for_keys(
        borrow: FormatBorrow<'core>,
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
            borrow,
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
            diagnostics: None,
            tag,
            m: MouseEvent::default(),
            entries: Vec::new(),
        });
        owner.add_queue_item(item);
        owner
    }

    /// Builds a queue-capable tree with a non-owning job client key and no target defaults.
    /// Port of `format_create()`; flags may still suppress job scheduling.
    pub fn new(
        borrow: FormatBorrow<'core>,
        client: Option<ClientKey>,
        item: impl Into<FormatQueueItem>,
        tag: FormatTag,
        flags: FormatFlags,
    ) -> Box<Self> {
        Self::new_for_keys(borrow, FormatContext::Jobs, client, item, tag, flags)
    }

    /// Builds a tree that cannot schedule jobs, while preserving queue metadata when an item is supplied.
    pub fn new_no_jobs(
        borrow: FormatBorrow<'core>,
        client: Option<ClientKey>,
        item: impl Into<FormatQueueItem>,
        tag: FormatTag,
        flags: FormatFlags,
    ) -> Box<Self> {
        Self::new_for_keys(borrow, FormatContext::NoJobs, client, item, tag, flags)
    }

    /// Names the queue item's client as job owner, then applies separately supplied target defaults.
    /// The item must be live; defaults may invoke mode callbacks after construction.
    fn new_defaults_with_context(
        borrow: FormatBorrow<'core>,
        context: FormatContext,
        item: FormatQueueItem,
        client: Option<ClientKey>,
        session: Option<SessionKey>,
        winlink: Option<WinLinkKey>,
        pane: Option<PaneKey>,
    ) -> Box<Self> {
        let tree_client = match item {
            FormatQueueItem::Id(item) => borrow
                .queue_store()
                .with_item(item, |item| item.client()),
            FormatQueueItem::None => None,
        };
        let mut tree =
            Self::new_for_keys(borrow, context, tree_client, item, FormatTag::None, FormatFlags::empty());
        tree.defaults(client, session, winlink, pane);
        tree
    }

    /// Constructs a normal expansion tree from explicit targets and an optional live queue origin.
    /// Related targets are defaulted before mode callbacks and the top paste-buffer snapshot are installed.
    pub fn new_with_defaults(
        borrow: FormatBorrow<'core>,
        item: impl Into<FormatQueueItem>,
        client: Option<ClientKey>,
        session: Option<SessionKey>,
        winlink: Option<WinLinkKey>,
        pane: Option<PaneKey>,
    ) -> Box<Self> {
        Self::new_defaults_with_context(borrow, FormatContext::Jobs, item.into(), client, session, winlink, pane)
    }

    /// Copies target identities from a snapshot into a new tree, then resolves normal defaults.
    /// The queue origin determines job ownership independently of the supplied target client.
    pub fn from_state(
        borrow: FormatBorrow<'core>,
        item: impl Into<FormatQueueItem>,
        client: Option<ClientKey>,
        target: ResolvedTarget,
    ) -> Box<Self> {
        Self::new_with_defaults(borrow, item, client, target.session, target.winlink, target.pane)
    }

    /// Constructs defaults from a live queue item's target snapshot; a missing queue origin is fatal.
    pub fn from_target(borrow: FormatBorrow<'core>, item: impl Into<FormatQueueItem>) -> Box<Self> {
        let item = item.into();
        match item {
            FormatQueueItem::Id(item) => {
                let (target_client, target) = borrow
                    .queue_store()
                    .with_item(item, |item| (item.target_client(), item.target()));
                Self::from_state(borrow, item, target_client, target)
            }
            FormatQueueItem::None => soma_platform::fatalx!("target format requires a queue item"),
        }
    }

    /// Keeps the target diagnostics of the original constructors before resolving defaults.
    /// Port of `format_defaults()`; optional debug output precedes the same default and mode-callback effects.
    pub fn defaults(
        &mut self,
        client: Option<ClientKey>,
        session: Option<SessionKey>,
        winlink: Option<WinLinkKey>,
        pane: Option<PaneKey>,
    ) {
        if log_get_level() != 0 {
            let (client_name, session_id, window_index, pane_id, mismatch) = self
                .borrow()
                .with_registry_and_clients(|models, clients| {
                    let client_object = client.and_then(|key| clients.client(key));
                    let session_object = session.and_then(|key| models.session(key));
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
                        .and_then(|key| models.winlink(key))
                        .map(WinLink::index);
                    let pane_id = pane
                        .and_then(|key| models.pane(key))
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
                soma_platform::log_debug!("format_defaults: c={}", LogBytes::new(&name));
            } else {
                soma_platform::log_debug!("format_defaults: c=none");
            }
            if let Some(id) = session_id {
                soma_platform::log_debug!("format_defaults: s=${id}");
            } else {
                soma_platform::log_debug!("format_defaults: s=none");
            }
            if let Some(index) = window_index {
                soma_platform::log_debug!("format_defaults: wl={index}");
            } else {
                soma_platform::log_debug!("format_defaults: wl=none");
            }
            if let Some(id) = pane_id {
                soma_platform::log_debug!("format_defaults: wp=%{id}");
            } else {
                soma_platform::log_debug!("format_defaults: wp=none");
            }
            if mismatch {
                soma_platform::log_debug!("format_defaults: session does not match");
            }
        }
        self.defaults_by_key(client, session, winlink, pane);
    }

    /// Sets explicit target keys, then resolves missing related targets before invoking mode defaults.
    /// Port of `format_defaults()`; classifies the explicit pane, link or session before filling relationships.
    /// Mode callbacks run after the registry borrow ends; existing window selection is retained and
    /// the current top paste buffer is cloned into the tree when present.
    pub fn defaults_by_key(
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
        let PaneDefaultTargets {
            session,
            winlink,
            pane,
            window,
            mode_active,
        } = self.pane_default_targets(client, session, winlink, pane);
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
        if let Some(pane) = pane
            && mode_active
        {
            self.add_pane_mode_defaults(pane);
        }
        if let Some(buffer) = self
            .borrow()
            .buffers()
            .get_top()
        {
            self.defaults_paste_buffer(&buffer);
        }
    }

    /// Port of `format_defaults_window()`: records only the supplied registered window key, without related defaults.
    pub(crate) fn defaults_window(&mut self, window: Option<&Window>) {
        self.set_window(window);
    }

    /// Resolves related identities and live mode admission in one joint model/client borrow.
    fn pane_default_targets(
        &self,
        client: Option<ClientKey>,
        session: Option<SessionKey>,
        winlink: Option<WinLinkKey>,
        pane: Option<PaneKey>,
    ) -> PaneDefaultTargets {
        let borrow = self.borrow;
        borrow.with_registry_and_clients(|models, clients| {
            let session = session.or_else(|| {
                client
                    .and_then(|key| clients.client(key))
                    .and_then(|client| client.session_key())
            });
            let winlink = winlink.or_else(|| {
                session
                    .and_then(|key| models.session(key))
                    .and_then(|session| session.current_key())
            });
            let linked_window = winlink
                .and_then(|key| models.winlink(key))
                .and_then(|link| link.window_key());
            let pane = pane.or_else(|| {
                linked_window
                    .and_then(|key| models.window_storage(key))
                    .and_then(|window| window.active_key())
            });
            let window = linked_window.or_else(|| {
                pane.and_then(|key| models.pane(key))
                    .and_then(Pane::window_key)
            });
            let mode_active = pane
                .and_then(|key| {
                    borrow
                        .presentation()
                        .pane_mode_facts(models, key)
                })
                .is_some_and(|facts| facts.active);
            PaneDefaultTargets {
                session,
                winlink,
                pane,
                window,
                mode_active,
            }
        })
    }

    /// Retains a paste-buffer snapshot for builtin reads, independently of later buffer-store changes.
    /// Port of `format_defaults_paste_buffer()`.
    pub fn defaults_paste_buffer(&mut self, buffer: &PasteBuffer) {
        self.paste_buffer = Some(buffer.clone());
    }
}

/// Test hooks other contexts' tests use; each forwards to one module-private accessor of the tree, and no accessor
/// is widened for them.
#[cfg(test)]
pub mod test_hooks {
    use soma_kernel::model_key::ClientKey;
    use soma_kernel::queue_item::QueueItemId;

    use super::{FormatContext, FormatFlags, FormatTree};
    use crate::jobs::cache_identity::FormatTag;

    /// `FormatTree::context`.
    pub fn context(tree: &FormatTree<'_>) -> FormatContext {
        tree.context()
    }

    /// `FormatTree::queue_item`.
    pub fn queue_item(tree: &FormatTree<'_>) -> Option<QueueItemId> {
        tree.queue_item()
    }

    /// `FormatTree::flags`.
    pub fn flags(tree: &FormatTree<'_>) -> FormatFlags {
        tree.flags()
    }

    /// `FormatTree::tag`.
    pub fn tag(tree: &FormatTree<'_>) -> FormatTag {
        tree.tag()
    }

    /// `FormatTree::has_entry`.
    pub fn has_entry(tree: &FormatTree<'_>, key: &[u8]) -> bool {
        tree.has_entry(key)
    }

    /// `FormatTree::create_child`.
    pub fn create_child<'core>(
        tree: &FormatTree<'core>,
        client: Option<ClientKey>,
        tag: FormatTag,
    ) -> FormatTree<'core> {
        tree.create_child(client, tag)
    }
}

#[cfg(test)]
mod tests {
    mod pane_sampling {
        use std::cell::RefCell;
        use std::cmp::Ordering;
        use std::collections::BTreeMap;

        use bstr::{BStr, BString};
        use soma_emulator::pane_screen_store::PaneScreenStore;
        use soma_emulator::pane_screens::PaneScreens;
        use soma_emulator::screen::screen::Screen;
        use soma_kernel::geometry::Size;
        use soma_kernel::model_key::PaneKey;
        use soma_kernel::pane_mode_facts::PaneModeFacts;
        use soma_mux::model_registry::ModelRegistry;
        use soma_mux::mux_state::MuxState;
        use soma_mux::options::option_view::OptionView;
        use soma_slots::companion_slots::CompanionSlots;

        use crate::format_tree::{FormatFlags, FormatTree};
        use crate::jobs::cache_identity::FormatTag;
        use crate::pane_presentation_access::{
            PaneModeKind, PaneModeSummary, PaneModeValue, PanePresentationAccess,
        };
        use crate::test_fixtures::{FormatFixture, ModelessPresentation};

        /// Values supplied by a particular live mode instance.
        struct ModeSample {
            name: &'static str,
            cursor_x: u32,
            line: &'static [u8],
        }

        /// A live presentation port: defaults are snapshots, cursor text is read lazily.
        #[derive(Default)]
        struct Presentation(RefCell<BTreeMap<PaneKey, ModeSample>>);

        fn cursor_text(tree: &mut FormatTree<'_>) -> Option<BString> {
            tree.borrow()
                .pane_mode_value(tree.pane_key()?, PaneModeValue::CursorLine)
        }

        impl PanePresentationAccess for Presentation {
            fn pane_mode_facts(&self, models: &ModelRegistry, pane: PaneKey) -> Option<PaneModeFacts> {
                models.pane(pane)?;
                Some(PaneModeFacts {
                    active: true,
                    hide_status: false,
                })
            }

            fn visit_visible_pane_screen(
                &self,
                mux: &MuxState,
                screens: &PaneScreenStore,
                pane: PaneKey,
                read: &mut dyn FnMut(&Screen),
            ) {
                ModelessPresentation.visit_visible_pane_screen(mux, screens, pane, read);
            }

            fn with_pane_search(&self, pane: PaneKey, read: &mut dyn FnMut(Option<&BStr>, bool)) {
                ModelessPresentation.with_pane_search(pane, read);
            }

            fn pane_mode_summary(&self, models: &ModelRegistry, pane: PaneKey) -> Option<PaneModeSummary> {
                models.pane(pane)?;
                let samples = self
                    .0
                    .borrow();
                let sample = samples.get(&pane)?;
                Some(PaneModeSummary {
                    count: 1,
                    kind: PaneModeKind::View,
                    name: Some(sample.name),
                })
            }

            fn pane_mode_value(&self, pane: PaneKey, _: PaneModeValue, _: OptionView<'_>) -> Option<BString> {
                self.0
                    .borrow()
                    .get(&pane)
                    .map(|sample| BString::from(sample.line))
            }

            fn copy_word(&self, pane: PaneKey, separators: &[u8], x: u32, y: u32) -> Option<BString> {
                ModelessPresentation.copy_word(pane, separators, x, y)
            }

            fn copy_line(&self, pane: PaneKey, y: u32) -> Option<BString> {
                ModelessPresentation.copy_line(pane, y)
            }

            fn copy_hyperlink(&self, pane: PaneKey, x: u32, y: u32) -> Option<BString> {
                ModelessPresentation.copy_hyperlink(pane, x, y)
            }

            fn add_pane_mode_defaults(
                &self,
                pane: PaneKey,
                _: OptionView<'_>,
                _: i64,
                tree: &mut FormatTree<'_>,
            ) {
                let samples = self
                    .0
                    .borrow();
                let sample = samples
                    .get(&pane)
                    .unwrap();
                tree.add(b"top_line_time", |value| value.bytes(b"0"));
                tree.add(b"copy_cursor_x", |value| write!(value, "{}", sample.cursor_x));
                tree.add_callback(b"copy_cursor_word", cursor_text);
                tree.add_callback(b"copy_cursor_line", cursor_text);
            }

            fn compare_pane_titles(
                &self,
                screens: &CompanionSlots<PaneKey, PaneScreens>,
                left: PaneKey,
                right: PaneKey,
            ) -> Ordering {
                ModelessPresentation.compare_pane_titles(screens, left, right)
            }
        }

        #[test]
        fn pane_defaults_live_builtins_and_lazy_values_keep_distinct_sampling_points() {
            let fixture = FormatFixture::new();
            let size = Size {
                width: 20,
                height: 5,
            };
            let first = fixture.model_pane(size);
            let second = fixture.model_pane(size);
            let presentation = Presentation::default();
            for (pane, line) in [(first, b"first".as_slice()), (second, b"second".as_slice())] {
                presentation
                    .0
                    .borrow_mut()
                    .insert(
                        pane,
                        ModeSample {
                            name: "view-mode",
                            cursor_x: 0,
                            line,
                        },
                    );
            }
            let mut tree = FormatTree::new_no_jobs(
                fixture.borrow_presenting(&presentation),
                None,
                None,
                FormatTag::None,
                FormatFlags::empty(),
            );
            tree.defaults_by_key(None, None, None, Some(first));
            assert_eq!(tree.get(b"top_line_time"), Some(b"0".into()));
            assert_eq!(tree.get(b"copy_cursor_x"), Some(b"0".into()));
            fixture.write_base(first, b"\x1b[4G");
            assert_eq!(tree.expand(b"#{cursor_x}"), b"3");
            fixture.write_base(first, b"\x1b[5G");
            assert_eq!(tree.expand(b"#{cursor_x}"), b"4");
            assert_eq!(tree.get(b"copy_cursor_x"), Some(b"0".into()));

            fixture
                .mux()
                .with_registry(|models| tree.set_pane(models.pane(second)));
            assert_eq!(tree.get(b"copy_cursor_word"), Some(b"second".into()));
            assert_eq!(tree.get(b"copy_cursor_line"), Some(b"second".into()));
            fixture
                .mux()
                .with_registry(|models| tree.set_pane(models.pane(first)));
            assert_eq!(tree.get(b"copy_cursor_word"), Some(b"second".into()));
            assert_eq!(tree.get(b"copy_cursor_line"), Some(b"second".into()));

            presentation
                .0
                .borrow_mut()
                .get_mut(&first)
                .unwrap()
                .cursor_x = 2;
            let mut child = tree.create_child(None, tree.tag());
            child.defaults_by_key(None, None, None, Some(first));
            assert_eq!(child.get(b"copy_cursor_x"), Some(b"2".into()));
            assert_eq!(child.get(b"copy_cursor_line"), Some(b"first".into()));
            assert_eq!(tree.with_base_screen(Screen::cursor_x), Some(4));
        }

        #[test]
        fn copy_cursor_lazy_reads_the_replacement_mode_only_on_its_first_lookup() {
            let fixture = FormatFixture::new();
            let pane = fixture.linked_pane();
            let presentation = Presentation::default();
            presentation
                .0
                .borrow_mut()
                .insert(
                    pane,
                    ModeSample {
                        name: "copy-mode",
                        cursor_x: 0,
                        line: b"",
                    },
                );
            let mut tree = FormatTree::new_no_jobs(
                fixture.borrow_presenting(&presentation),
                None,
                None,
                FormatTag::None,
                FormatFlags::empty(),
            );
            tree.defaults_by_key(None, None, None, Some(pane));
            assert!(tree.has_entry(b"copy_cursor_line"));
            assert!(
                !tree
                    .resolved_entries()
                    .any(|(key, _)| key == b"copy_cursor_line")
            );
            presentation
                .0
                .borrow_mut()
                .insert(
                    pane,
                    ModeSample {
                        name: "view-mode",
                        cursor_x: 0,
                        line: b"replacement",
                    },
                );
            assert_eq!(tree.get(b"copy_cursor_line"), Some(b"replacement".into()));
            presentation
                .0
                .borrow_mut()
                .get_mut(&pane)
                .unwrap()
                .line = b"later";
            assert_eq!(tree.get(b"copy_cursor_line"), Some(b"replacement".into()));
            assert_eq!(tree.expand(b"#{pane_mode}"), b"view-mode");
        }
    }

    mod os_contract {
        /// Given the format numeric limit, when used, then the fixed C contract is unchanged.
        #[test]
        fn numeric_limit_keeps_its_value() {
            // When / Then
            assert_eq!(i64::MAX, 9_223_372_036_854_775_807);
        }
    }

    mod timestamp_values {
        /// Given production-set timestamps, when expanded, then builtins print seconds without fractions.
        #[test]
        fn activity_and_creation_print_only_whole_seconds() {
            use jiff::Timestamp;
            use soma_kernel::geometry::Size;
            use soma_mux::window::windows::Windows;

            use crate::test_fixtures::FormatFixture;

            // Given
            let fixture = FormatFixture::new();
            let client = fixture.client(b"times");
            let pane = fixture.model_pane(Size::default());
            fixture
                .borrow()
                .clients()
                .with_clients_mut(|clients| {
                    clients
                        .client_mut(client)
                        .unwrap()
                        .record_key_activity(Timestamp::new(12345, 999_999_000).unwrap());
                });
            let mut tree = fixture.tree();
            tree.defaults_by_key(Some(client), None, None, Some(pane));
            let format = b"#{client_activity}|#{window_activity}";

            // When / Then
            assert_eq!(tree.expand(format), b"12345|", "an unset timestamp expands to empty bytes");

            // A fresh expansion reads the window's production activity sample, not a cached value.
            let window = fixture
                .mux()
                .with_registry(|registry| {
                    registry
                        .pane(pane)
                        .unwrap()
                        .window_key()
                        .unwrap()
                });
            Windows::new(fixture.mux()).update_activity(window);
            let seconds = fixture
                .mux()
                .with_registry(|registry| {
                    registry
                        .window(window)
                        .unwrap()
                        .activity_time()
                        .as_second()
                });
            let expected = format!("12345|{seconds}");
            assert_eq!(tree.expand(format), expected.as_bytes());
        }
    }

    use super::{BString, FormatFlags, FormatTag, FormatTree, ModelRegistry};
    use crate::test_fixtures::{FormatFixture, LazySource};

    type Reported = (Vec<u8>, Option<Vec<u8>>);
    static EMPTY_SOURCE: LazySource = LazySource::new(Some(b""));
    static EACH_SOURCE: LazySource = LazySource::new(Some(b"lazy value"));
    static MERGE_SOURCE: LazySource = LazySource::new(Some(b"never merged"));

    mod target_kind {
        use super::FormatFixture;
        use crate::test_fixtures::register_session_at as register_session;

        /// Given related targets, when defaults fill missing targets, then only the explicit target selects format kind.
        #[test]
        fn explicit_targets_select_one_builtin_kind_before_defaults() {
            use tokio::runtime;

            use crate::test_fixtures::install_non_command_defaults;
            // Given
            let runtime = runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let fixture = FormatFixture::new();
            install_non_command_defaults(
                fixture
                    .mux()
                    .globals(),
            );
            let pane = fixture.linked_pane();
            let window = fixture
                .mux()
                .with_registry(|registry| {
                    let pane = registry
                        .pane(pane)
                        .unwrap();
                    pane.window_key()
                        .unwrap()
                });
            let session = register_session(fixture.mux(), 7, b"format-kind", 0);
            let winlink = soma_mux::session::sessions::Sessions::new(fixture.mux())
                .link_window(session, window, 4)
                .unwrap();
            fixture
                .mux()
                .with_registry_mut(|registry| {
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
                let mut tree = fixture.tree();
                // When
                tree.defaults_by_key(None, session, winlink, pane);
                let result = tree.expand(b"#{session_format}|#{window_format}|#{pane_format}");
                // Then
                assert_eq!(result.as_slice(), expected, "targets {session:?} {winlink:?} {pane:?}");
            }
        }
    }

    mod model_fields {
        use soma_kernel::model_key::WindowKey;
        use soma_mux::mux_borrow::MuxBorrow;
        use soma_mux::session::sessions::Sessions;
        use soma_mux::window::flags::WinLinkFlags;
        use soma_mux::window::windows::Windows;

        use super::{BString, FormatFixture};
        use crate::test_fixtures::{
            add_link_alerts, install_non_command_defaults, register_session_at as register_session,
        };

        /// Registers a named window without starting processes or applying global option defaults.
        fn register_window(mux: MuxBorrow<'_>, name: &[u8]) -> WindowKey {
            install_non_command_defaults(mux.globals());
            let windows = Windows::new(mux);
            let window = windows.register_window(93, 27, 8, 16);
            windows.commit_name(window, BString::from(name));
            window
        }

        /// Given registered byte names and geometry, when defaults resolve related targets,
        /// then public IDs, dimensions, attachment counts and raw paths retain their bytes.
        #[test]
        fn related_targets_keep_identity_geometry_and_byte_names() {
            // Given
            let fixture = FormatFixture::new();
            let session = register_session(fixture.mux(), 7, b"session-\xff", 0);
            let window = register_window(fixture.mux(), b"window-\xfe");
            let link = Sessions::new(fixture.mux())
                .link_window(session, window, 4)
                .unwrap();
            fixture
                .mux()
                .with_registry_mut(|registry| {
                    let session = registry
                        .session_mut(session)
                        .unwrap();
                    session.set_current_key(Some(link));
                    session.note_attached_client();
                    session.note_attached_client();
                    session.set_cwd(BString::from(b"/work/\xff"));
                });
            let mut tree = fixture.tree();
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
            let fixture = FormatFixture::new();
            let session = register_session(fixture.mux(), 7, b"session", 0);
            let first = register_window(fixture.mux(), b"first-\xff");
            let second = register_window(fixture.mux(), b"second-\xfe");
            let first_link = Sessions::new(fixture.mux())
                .link_window(session, first, 2)
                .unwrap();
            let second_link = Sessions::new(fixture.mux())
                .link_window(session, second, 9)
                .unwrap();
            let sessions = Sessions::new(fixture.mux());
            sessions.commit_current(session, Some(first_link));
            sessions.commit_current(session, Some(second_link));
            add_link_alerts(fixture.mux(), first_link, WinLinkFlags::ACTIVITY | WinLinkFlags::BELL);
            add_link_alerts(fixture.mux(), second_link, WinLinkFlags::SILENCE);
            let mut tree = fixture.tree();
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
            let fixture = FormatFixture::new();
            let session = register_session(fixture.mux(), 7, b"session", 0);
            let mux = fixture.mux();
            let globals = mux.globals();
            globals
                .global_environment()
                .borrow_mut()
                .set(b"LOCAL", b"global", false);
            globals
                .global_environment()
                .borrow_mut()
                .set(b"FALLBACK", b"fallback-\xfe", false);
            mux.with_registry_mut(|registry| {
                let environment = registry
                    .session_mut(session)
                    .unwrap()
                    .environ_mut();
                environment.set(b"LOCAL", b"local-\xff", false);
                environment.clear(b"FALLBACK");
            });
            let mut tree = fixture.tree();
            tree.defaults_by_key(None, Some(session), None, None);

            // When
            let result = tree.expand(b"#{LOCAL}|#{FALLBACK}|#{MISSING}");

            // Then
            assert_eq!(result, b"local-\xff|fallback-\xfe|", "{result:?}");
        }
    }

    mod construction {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::task::{Context, Wake, Waker};

        use soma_client::client_view::ClientView;
        use soma_kernel::deferred_free::DeferredFree;
        use soma_kernel::pane_id::PaneId;

        use super::{FormatFixture, FormatFlags, FormatTag, FormatTree};

        /// C format_log1 remains synchronous in child trees and reentrant format callbacks.
        #[test]
        fn child_diagnostics_borrow_the_caller_and_cover_callback_reentry() {
            use std::cell::RefCell;
            use std::rc::Rc;

            use soma_queue::queue_item_batch::cmdq_get_command;

            use crate::test_fixtures::{command_list, discard_global_queue, install_non_command_defaults};

            fn reenter(tree: &mut FormatTree<'_>) -> Option<bstr::BString> {
                Some(tree.expand(b"raw-\xff"))
            }

            let fixture = FormatFixture::new();
            install_non_command_defaults(
                fixture
                    .mux()
                    .globals(),
            );
            let clients = fixture
                .borrow()
                .clients();
            let list = command_list(
                clients
                    .queue()
                    .list_groups(),
                fixture
                    .mux()
                    .widths(),
                &[b"set-buffer", b"payload"],
            );
            let item = clients
                .admission()
                .append(None, cmdq_get_command(list, None));
            let messages = RefCell::new(Vec::new());
            let mut parent =
                FormatTree::new_no_jobs(fixture.borrow(), None, item, FormatTag::None, FormatFlags::VERBOSE);
            parent.set_diagnostics(Rc::new(|id, depth, bytes| {
                assert_eq!(id, item);
                assert_eq!(depth, 1);
                // The callback can reborrow the store: no queue borrow crosses a diagnostic.
                clients
                    .queue()
                    .with_item(id, |_| {});
                messages
                    .borrow_mut()
                    .push(bytes.to_vec());
            }));
            let mut child = parent.create_child(None, FormatTag::None);
            child.add_callback(b"nested", reenter);

            assert_eq!(child.expand(b"#{nested}"), b"raw-\xff");
            let expected: &[&[u8]] = &[
                b"expanding format: #{nested}",
                b"found #{}: nested",
                b"expanding format: raw-\xff",
                b"result is: raw-\xff",
                b"format 'nested' found: raw-\xff",
                b"replaced 'nested' with 'raw-\xff'",
                b"result is: raw-\xff",
            ];
            assert_eq!(*messages.borrow(), expected);
            drop(child);
            drop(parent);
            discard_global_queue(clients.queue());
        }

        /// Parent and child carry independent entries and non-owning client keys in either drop order.
        #[test]
        fn parent_and_child_leave_job_client_pins_unchanged_in_either_order() {
            for parent_first in [true, false] {
                let fixture = FormatFixture::new();
                let owner = fixture.client(b"job-owner");
                let target = fixture.client(b"target");
                let clients = fixture
                    .borrow()
                    .clients();
                let mut parent = FormatTree::new_no_jobs(
                    fixture.borrow(),
                    Some(owner),
                    None,
                    FormatTag::None,
                    FormatFlags::empty(),
                );
                assert_eq!(clients.with_clients(|clients| clients.client_pins(owner)), Some(1));
                parent.defaults_by_key(Some(target), None, None, None);
                parent.add_owned(
                    b"parent",
                    b"parent-value"
                        .as_slice()
                        .into(),
                );
                let mut child = parent.create_child(Some(owner), parent.tag());
                child.defaults_by_key(Some(target), None, None, None);
                child.add_owned(
                    b"child",
                    b"child-value"
                        .as_slice()
                        .into(),
                );
                assert_eq!(child.job_client_key(), Some(owner));
                assert_eq!(child.target_client_key(), Some(target));
                assert_eq!(clients.with_clients(|clients| clients.client_pins(owner)), Some(1));
                assert_eq!(clients.with_clients(|clients| clients.client_pins(target)), Some(1));

                if parent_first {
                    drop(parent);
                    assert_eq!(clients.with_clients(|clients| clients.client_pins(owner)), Some(1));
                    assert_eq!(
                        fixture
                            .mux()
                            .deferred_frees()
                            .turn_cutoff(1),
                        0
                    );
                    assert_eq!(
                        child.get(b"child"),
                        Some(
                            b"child-value"
                                .as_slice()
                                .into()
                        )
                    );
                    drop(child);
                } else {
                    drop(child);
                    assert_eq!(clients.with_clients(|clients| clients.client_pins(owner)), Some(1));
                    assert_eq!(
                        fixture
                            .mux()
                            .deferred_frees()
                            .turn_cutoff(1),
                        0
                    );
                    assert_eq!(
                        parent.get(b"parent"),
                        Some(
                            b"parent-value"
                                .as_slice()
                                .into()
                        )
                    );
                    drop(parent);
                }

                assert_eq!(clients.with_clients(|clients| clients.client_pins(owner)), Some(1));
                assert_eq!(clients.with_clients(|clients| clients.client_pins(target)), Some(1));
                assert_eq!(
                    fixture
                        .mux()
                        .deferred_frees()
                        .turn_cutoff(1),
                    0
                );
            }
        }

        struct WakeCount(AtomicUsize);

        impl Wake for WakeCount {
            fn wake(self: Arc<Self>) {
                self.0
                    .fetch_add(1, Ordering::SeqCst);
            }
        }

        /// Trees never change client pins or pending work; only the actual client's final release defers and wakes.
        #[test]
        fn tree_creation_and_drop_leave_client_pins_and_pending_work_unchanged() {
            let fixture = FormatFixture::new();
            let client = fixture.client(b"format-client");
            let clients = fixture
                .borrow()
                .clients();
            let wakes = Arc::new(WakeCount(AtomicUsize::new(0)));
            let waker = Waker::from(Arc::clone(&wakes));
            let context = Context::from_waker(&waker);
            fixture
                .borrow()
                .pending()
                .register(&context);

            let mut tree = FormatTree::new_no_jobs(
                fixture.borrow(),
                Some(client),
                None,
                FormatTag::None,
                FormatFlags::NO_JOBS,
            );
            tree.add_owned(
                b"owned",
                b"value"
                    .as_slice()
                    .into(),
            );
            assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(1));
            drop(tree);
            assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(1));
            assert_eq!(
                fixture
                    .mux()
                    .deferred_frees()
                    .turn_cutoff(1),
                0
            );
            assert_eq!(
                wakes
                    .0
                    .load(Ordering::SeqCst),
                0
            );

            ClientView::new(clients, client).release();
            assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(0));
            assert_eq!(
                wakes
                    .0
                    .load(Ordering::SeqCst),
                1
            );
            let mut remaining = fixture
                .mux()
                .deferred_frees()
                .turn_cutoff(2);
            assert_eq!(
                fixture
                    .mux()
                    .deferred_frees()
                    .pop(&mut remaining),
                Some(DeferredFree::Client(client))
            );
            assert_eq!(
                fixture
                    .mux()
                    .deferred_frees()
                    .pop(&mut remaining),
                None
            );
        }

        /// Given all tree flags and a pane tag, when a child is built, then it inherits job suppression and identity.
        #[test]
        fn children_preserve_flags_tag_and_disabled_jobs() {
            use std::ptr;
            // Given
            let fixture = FormatFixture::new();
            let flags = FormatFlags::STATUS | FormatFlags::FORCE | FormatFlags::NO_JOBS | FormatFlags::VERBOSE;
            let tree = FormatTree::new(fixture.borrow(), None, None, FormatTag::Pane(PaneId::new(7)), flags);

            // When
            let mut child = tree.create_child(None, tree.tag());
            let output = child.expand(b"before#(printf should-not-run)after");

            // Then
            assert_eq!(tree.flags(), flags, "constructor lost flags");
            assert_eq!(child.flags(), tree.flags(), "child lost flags");
            assert_eq!(child.tag(), tree.tag(), "child lost cache identity");
            assert!(ptr::eq(
                child
                    .borrow()
                    .mux()
                    .mux(),
                tree.borrow()
                    .mux()
                    .mux()
            ));
            assert!(ptr::eq(
                child
                    .borrow()
                    .queue_store(),
                tree.borrow()
                    .queue_store()
            ));
            assert!(ptr::eq(
                child
                    .borrow()
                    .clients()
                    .clients(),
                tree.borrow()
                    .clients()
                    .clients()
            ));
            assert_eq!(output, b"beforeafter", "disabled job changed literal output");
            assert_eq!(
                fixture
                    .borrow()
                    .jobs()
                    .with_registry(|jobs| jobs
                        .format_job_keys_all()
                        .count()),
                0
            );
        }
    }

    mod borrowed_root {
        use super::{BString, FormatFixture, FormatFlags, FormatTag, FormatTree, ModelRegistry};
        use crate::test_fixtures::register_session;

        #[test]
        fn queue_items_keep_jobs_context_without_scheduling_jobs() {
            use soma_queue::queue_item_batch::cmdq_get_command;
            use soma_queue::queue_owner::QueueOwner;

            use crate::format_tree::FormatContext;
            use crate::test_fixtures;

            let fixture = FormatFixture::new();
            let formats = fixture.borrow();
            let clients = formats.clients();
            let list = test_fixtures::command_list(
                clients
                    .queue()
                    .list_groups(),
                fixture
                    .mux()
                    .widths(),
                &[b"display-message", b"executed"],
            );
            let item = clients
                .admission()
                .append(None, cmdq_get_command(list, None));
            let mut tree = FormatTree::new_no_jobs(formats, None, item, FormatTag::None, FormatFlags::empty());
            assert!(matches!(tree.context(), FormatContext::Jobs), "queue context is not Jobs");
            assert_eq!(tree.queue_item(), Some(item), "queue identity changed");
            assert!(
                tree.flags()
                    .contains(FormatFlags::NO_JOBS),
                "no-jobs flag was lost"
            );
            assert_eq!(tree.expand(b"#(printf should-not-run)"), b"", "job expansion was enabled");
            assert_eq!(
                formats
                    .jobs()
                    .with_registry(|jobs| jobs
                        .format_job_keys_all()
                        .count()),
                0
            );
            assert_eq!(
                clients
                    .queue()
                    .with_queue(QueueOwner::Global, |queue| queue
                        .items()
                        .iter()
                        .copied()
                        .collect::<Vec<_>>()),
                [item],
                "format construction must not execute the queue"
            );
            drop(tree);
            test_fixtures::discard_global_queue(clients.queue());
        }

        fn reentrant_value(tree: &mut FormatTree<'_>) -> Option<BString> {
            register_session(
                tree.borrow()
                    .mux(),
            );
            Some(BString::from(b"value-\xff"))
        }

        /// Given an explicit root with no installed role, when a lazy producer re-enters the registry,
        /// then the tree uses its borrowed root and caches the original bytes once.
        #[test]
        fn lazy_reentry_uses_the_borrowed_root_without_a_role() {
            // Given
            let fixture = FormatFixture::new();
            let mut tree =
                FormatTree::new_no_jobs(fixture.borrow(), None, None, FormatTag::None, FormatFlags::empty());
            tree.add_callback(b"value", reentrant_value);

            // When
            let first = tree.expand(b"#{value}");
            let second = tree.expand(b"#{value}");

            // Then
            assert_eq!(first, b"value-\xff", "{first:?}");
            assert_eq!(second, first, "cached value changed");
            assert_eq!(
                fixture
                    .mux()
                    .with_registry(ModelRegistry::next_session_id),
                1,
                "producer ran twice"
            );
        }
    }

    fn empty_source_cb(_tree: &mut FormatTree<'_>) -> Option<BString> {
        EMPTY_SOURCE.produce()
    }
    fn each_source_cb(_tree: &mut FormatTree<'_>) -> Option<BString> {
        EACH_SOURCE.produce()
    }
    fn merge_source_cb(_tree: &mut FormatTree<'_>) -> Option<BString> {
        MERGE_SOURCE.produce()
    }

    fn collect(tree: &mut FormatTree<'_>) -> Vec<Reported> {
        let mut collected = Vec::new();
        tree.each(|key, value| collected.push((key.to_vec(), value.map(|value| value.to_vec()))));
        collected
    }

    mod mouse_status {
        use soma_kernel::mouse::MouseEvent;
        use soma_tty::client_tty::tty::TtyFlags;

        use super::FormatFixture;

        /// Given a valid status mouse event, when startup changes, then coordinates appear only in a started tty.
        #[test]
        fn status_coordinates_require_startup_and_a_status_row() {
            // Given
            let fixture = FormatFixture::new();
            let client = fixture.client(b"mouse");
            let mut tree = fixture.tree();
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
            fixture
                .borrow()
                .clients()
                .with_clients_mut(|clients| {
                    clients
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
            let fixture = FormatFixture::new();
            let client = fixture.client(b"bottom-mouse");
            fixture
                .borrow()
                .clients()
                .with_clients_mut(|clients| {
                    let client = clients
                        .client_mut(client)
                        .unwrap();
                    client
                        .tty_mut()
                        .insert_flags(TtyFlags::STARTED)
                });
            let mut tree = fixture.tree();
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
        let fixture = FormatFixture::new();
        let mut from = fixture.tree();
        from.add(b"copied\0", |message| message.bytes(b"yes\0"));
        from.add_callback(b"lazy\0", merge_source_cb);
        from.add_time(b"stamp\0", 99);
        from.add_time(b"zero\0", 0);
        let mut tree = fixture.tree();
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
        let fixture = FormatFixture::armed();
        let mut tree = fixture.tree();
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
        let fixture = FormatFixture::armed();
        let mut tree = fixture.tree();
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
        let fixture = FormatFixture::armed();
        let mut tree = fixture.tree();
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
        let fixture = FormatFixture::armed();
        let formats = fixture.borrow();
        assert_eq!(
            formats
                .start_time()
                .get()
                .as_second(),
            0,
            "no server has set the start time"
        );
        let mut tree = fixture.tree();
        let collected = collect(&mut tree);
        assert!(
            collected.contains(&(b"start_time".to_vec(), Some(b"0".to_vec()))),
            "a zero builtin timestamp is reported, not skipped"
        );
    }

    #[test]
    fn a_builtin_that_answers_nothing_reports_only_the_tree_entry() {
        let fixture = FormatFixture::armed();
        let mut tree = fixture.tree();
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
        let fixture = FormatFixture::armed();
        let mut tree = fixture.tree();
        let collected = collect(&mut tree);
        assert!(
            collected
                .contains(&(b"socket_path".to_vec(), Some(b"/nonexistent/soma-format-entry-tests".to_vec())))
        );
    }

    #[test]
    fn absent_targets_do_not_invoke_readers() {
        let fixture = FormatFixture::new();
        let tree = fixture.tree();
        assert_eq!(tree.with_session(|_| panic!("absent session read")), None::<()>);
        assert_eq!(tree.with_winlink(|_| panic!("absent winlink read")), None::<()>);
        assert_eq!(tree.with_window(|_| panic!("absent window read")), None::<()>);
        assert_eq!(tree.with_pane(|_| panic!("absent pane read")), None::<()>);
        assert_eq!(tree.with_target_client(|_| panic!("absent client read")), None::<()>);
        assert_eq!(tree.with_job_client(|_| panic!("absent job client read")), None::<()>);
    }

    /// Given separate client identities, when read, then the target and job owner remain distinct.
    #[test]
    fn client_reads_keep_target_and_job_owner_separate() {
        use soma_client::client::Client;
        let fixture = FormatFixture::new();
        let target = fixture.client(b"target");
        let job_owner = fixture.client(b"job-owner");
        let mut tree = FormatTree::new_no_jobs(
            fixture.borrow(),
            Some(job_owner),
            None,
            FormatTag::None,
            FormatFlags::empty(),
        );
        tree.defaults_by_key(Some(target), None, None, None);

        assert_eq!(tree.with_target_client(Client::key), Some(Some(target)));
        assert_eq!(tree.with_job_client(Client::key), Some(Some(job_owner)));
        fixture
            .borrow()
            .clients()
            .with_clients_mut(|clients| {
                assert_eq!(clients.client_pins(target), Some(1));
                assert_eq!(clients.client_pins(job_owner), Some(1));
            });
        drop(tree);
        assert_eq!(
            fixture
                .borrow()
                .clients()
                .with_clients(|clients| clients.client_pins(job_owner)),
            Some(1)
        );
    }

    #[test]
    fn model_reads_release_the_registry_before_the_next_operation() {
        use crate::test_fixtures::register_session;

        let fixture = FormatFixture::new();
        let tree = fixture.tree();
        let before = tree.with_model(Some(()), |registry, ()| Some(registry), ModelRegistry::next_session_id);
        register_session(
            tree.borrow()
                .mux(),
        );
        let after = tree.with_model(Some(()), |registry, ()| Some(registry), ModelRegistry::next_session_id);
        assert_eq!(after, before.map(|id| id + 1));
    }

    #[test]
    fn builtin_timestamps_are_read_again_and_zero_remains_a_value() {
        let fixture = FormatFixture::armed();
        let mut tree = fixture.tree();
        let start_time = |tree: &mut FormatTree<'_>| {
            let entries = collect(tree);
            entries
                .into_iter()
                .find(|(key, _)| key == b"start_time")
                .expect("builtin timestamp missing")
                .1
        };
        assert_eq!(start_time(&mut tree), Some(b"0".to_vec()));
        tree.borrow()
            .start_time()
            .set(jiff::Timestamp::from_second(42).unwrap());
        assert_eq!(start_time(&mut tree), Some(b"42".to_vec()));
        tree.borrow()
            .start_time()
            .set(jiff::Timestamp::UNIX_EPOCH);
        assert_eq!(start_time(&mut tree), Some(b"0".to_vec()));
    }
}
