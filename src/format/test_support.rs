use super::format_borrow::FormatBorrowInit;
use super::format_start_state::FormatStartState;
use super::jobs::format_job_store::FormatJobStore;
use super::jobs::{FormatJobScope, OwnedFormatBytes};
use super::pane_presentation_access::PaneModeValue;
use super::{
    FormatBorrow, FormatFlags, FormatJob, FormatTag, FormatTree, PaneModeKind, PaneModeSummary,
    PanePresentationAccess,
};
use crate::client::test_support::ClientFixture;
use crate::emulator::screen::Screen;
use crate::emulator::test_support::EmulatorFixture;
use crate::emulator::{PaneScreenStore, PaneScreens};
use crate::kernel::model_key::{FormatJobKey, PaneKey};
use crate::kernel::{CompanionSlots, PaneModeFacts};
use crate::mux::mux_state::MuxState;
use crate::mux::options::OptionView;
use crate::mux::test_support::MuxFixture;
use crate::mux::{ModelRegistry, MuxBorrow};
use crate::platform::TimeLocale;
use bstr::{BStr, BString};
use jiff::Timestamp;
#[cfg(test)]
use soma_test_harness::ChildTest;
use std::cell::{Cell, RefCell};
use std::cmp;
#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};

/// The format layer's own fixture: the client fixture's stores plus every store the format bundle lends (the job
/// cache, pending starts, the role's time locale, start time and socket path) and a modeless pane presentation. Paste
/// buffers and style links are the emulator fixture's, shared with the lower bundles as the role root shares its own.
/// Pane modes belong to ui and do not exist here.
pub struct FormatFixture {
    clients: ClientFixture,
    jobs: FormatJobStore,
    starts: FormatStartState,
    time_locale: TimeLocale,
    start_time: Cell<Timestamp>,
    socket_path: RefCell<BString>,
    presentation: ModelessPresentation,
}

impl FormatFixture {
    /// Fresh stores without option defaults, POSIX time formatting and the epoch as start time, as an empty role root
    /// starts.
    pub fn new() -> Self {
        Self {
            clients: ClientFixture::new(),
            jobs: FormatJobStore::new(),
            starts: FormatStartState::new(),
            time_locale: TimeLocale::POSIX,
            start_time: Cell::new(Timestamp::UNIX_EPOCH),
            socket_path: RefCell::new(BString::default()),
            presentation: ModelessPresentation,
        }
    }

    /// A fresh fixture with a socket path, the one server value a bare tree still reads when it visits every builtin.
    pub fn armed() -> Self {
        let fixture = Self::new();
        *fixture
            .socket_path
            .borrow_mut() = BString::from(b"/nonexistent/soma-format-entry-tests");
        fixture
    }

    /// The format bundle over this fixture's stores, assembled as the role root assembles it.
    pub fn borrow(&self) -> FormatBorrow<'_> {
        self.borrow_presenting(&self.presentation)
    }

    /// The format bundle with `presentation` answering pane presentation queries: a layer above that owns pane modes
    /// passes its own pane state, as the role root passes ui's.
    pub fn borrow_presenting<'a>(&'a self, presentation: &'a dyn PanePresentationAccess) -> FormatBorrow<'a> {
        let emulator = self
            .clients
            .emulator();
        FormatBorrow::new(FormatBorrowInit {
            clients: self
                .clients
                .borrow(),
            jobs: &self.jobs,
            starts: &self.starts,
            buffers: emulator.buffers(),
            time_locale: &self.time_locale,
            start_time: &self.start_time,
            socket_path: &self.socket_path,
            style_links: emulator.style_links(),
            presentation,
        })
    }

    /// A targetless tree with no job context, built with the same constructor as the root's `formats::tree`.
    pub fn tree(&self) -> Box<FormatTree<'_>> {
        FormatTree::new_no_jobs(self.borrow(), None, None, FormatTag::None, FormatFlags::empty())
    }

    /// The client fixture below, for its client, session and terminal steps.
    pub fn clients(&self) -> &ClientFixture {
        &self.clients
    }

    pub fn mux(&self) -> MuxBorrow<'_> {
        self.clients
            .mux()
    }

    /// The mux fixture below, for its model-building steps (windows, panes, links, detached screen writes).
    pub fn mux_fixture(&self) -> &MuxFixture {
        self.clients
            .mux_fixture()
    }

    /// The emulator stores below the mux: screen resources, writers, character and width tables.
    pub fn emulator(&self) -> &EmulatorFixture {
        self.clients
            .emulator()
    }
}

/// The pane presentation of a role with no pane in any mode. Answers only from lower-layer data, as the ui's
/// presentation answers for a pane without a mode: default facts, an empty mode stack, the base screen (a default
/// screen for a pane without screens), no search and no mode values.
pub struct ModelessPresentation;

impl ModelessPresentation {
    fn with_base_screen<R>(screens: Option<&PaneScreens>, read: impl FnOnce(&Screen) -> R) -> R {
        match screens {
            Some(screens) => read(screens.base()),
            None => read(&Screen::default()),
        }
    }
}

impl PanePresentationAccess for ModelessPresentation {
    fn pane_mode_facts(&self, models: &ModelRegistry, pane: PaneKey) -> Option<PaneModeFacts> {
        models.pane(pane)?;
        Some(PaneModeFacts::default())
    }

    fn visit_visible_pane_screen(
        &self,
        mux: &MuxState,
        screens: &PaneScreenStore,
        pane: PaneKey,
        read: &mut dyn FnMut(&Screen),
    ) {
        mux.assert_registry_unborrowed();
        screens.assert_unborrowed();
        let registry = mux
            .registry()
            .borrow();
        let screens = screens.borrow();
        if registry
            .pane(pane)
            .is_some()
        {
            Self::with_base_screen(screens.get(pane), read);
        }
    }

    fn with_pane_search(&self, _pane: PaneKey, read: &mut dyn FnMut(Option<&BStr>, bool)) {
        read(None, false);
    }

    fn pane_mode_summary(&self, models: &ModelRegistry, pane: PaneKey) -> Option<PaneModeSummary> {
        models.pane(pane)?;
        Some(PaneModeSummary {
            count: 0,
            kind: PaneModeKind::Other,
            name: None,
        })
    }

    fn pane_mode_value(
        &self,
        _pane: PaneKey,
        _value: PaneModeValue,
        _options: OptionView<'_>,
    ) -> Option<BString> {
        None
    }

    fn copy_word(&self, _pane: PaneKey, _separators: &[u8], _x: u32, _y: u32) -> Option<BString> {
        None
    }

    fn copy_line(&self, _pane: PaneKey, _y: u32) -> Option<BString> {
        None
    }

    fn copy_hyperlink(&self, _pane: PaneKey, _x: u32, _y: u32) -> Option<BString> {
        None
    }

    fn add_pane_mode_defaults(
        &self,
        _pane: PaneKey,
        _options: OptionView<'_>,
        _start_time_seconds: i64,
        _tree: &mut FormatTree,
    ) {
    }

    fn compare_pane_titles(
        &self,
        screens: &CompanionSlots<PaneKey, PaneScreens>,
        left: PaneKey,
        right: PaneKey,
    ) -> cmp::Ordering {
        Self::with_base_screen(screens.get(left), |left| {
            Self::with_base_screen(screens.get(right), |right| {
                left.title()
                    .cmp(right.title())
            })
        })
    }
}

/// Named forwarders to the format tree's module-private accessors and crate-private steps.
pub mod format_tree {
    use crate::emulator::screen::Screen;
    use crate::format::FormatTree;
    use crate::kernel::model_key::PaneKey;
    use crate::kernel::mouse::MouseEvent;
    use bstr::BString;

    pub use crate::format::test_hooks::{context, create_child, flags, has_entry, queue_item, tag};

    /// `FormatTree::get`.
    pub fn get(tree: &mut FormatTree, key: &[u8]) -> Option<BString> {
        tree.get(key)
    }

    /// `FormatTree::set_queue_mouse`.
    pub fn set_queue_mouse(tree: &mut FormatTree, mouse: MouseEvent) {
        tree.set_queue_mouse(mouse);
    }

    /// `FormatTree::add_pane_mode_defaults`.
    pub fn add_pane_mode_defaults(tree: &mut FormatTree, pane: PaneKey) {
        tree.add_pane_mode_defaults(pane);
    }

    /// `FormatTree::with_base_screen`.
    pub fn with_base_screen<R>(tree: &FormatTree, read: impl FnOnce(&Screen) -> R) -> Option<R> {
        tree.with_base_screen(read)
    }
}

/// Named forwarders to the format bundle's crate-private reads.
pub mod format_borrow {
    use crate::client::ClientRegistry;
    use crate::format::{FormatBorrow, PaneModeSummary};
    use crate::kernel::model_key::PaneKey;

    /// `FormatBorrow::pane_mode_summary`.
    pub fn pane_mode_summary(formats: FormatBorrow<'_>, pane: PaneKey) -> Option<PaneModeSummary> {
        formats.pane_mode_summary(pane)
    }

    /// `FormatBorrow::with_clients_mut`.
    pub fn with_clients_mut<R>(formats: FormatBorrow<'_>, update: impl FnOnce(&mut ClientRegistry) -> R) -> R {
        formats.with_clients_mut(update)
    }
}

/// Named forwarders to the job registry's crate-private lookups.
pub mod format_job_registry {
    use crate::format::{FormatJob, FormatJobRegistry, FormatJobScope, FormatTag};
    use crate::kernel::model_key::{ClientKey, FormatJobKey};

    /// `FormatJobRegistry::format_job`.
    pub fn format_job(jobs: &FormatJobRegistry, key: FormatJobKey) -> Option<&FormatJob> {
        jobs.format_job(key)
    }

    /// `FormatJobRegistry::format_job_mut`.
    pub fn format_job_mut(jobs: &mut FormatJobRegistry, key: FormatJobKey) -> Option<&mut FormatJob> {
        jobs.format_job_mut(key)
    }

    /// `FormatJobRegistry::format_job_key` in a client's scope. The scope type is crate-private, so this takes the
    /// client the scope is derived from, as the job expander derives it.
    pub fn format_job_key(
        jobs: &FormatJobRegistry,
        client: ClientKey,
        tag: FormatTag,
        command: &[u8],
    ) -> Option<FormatJobKey> {
        jobs.format_job_key(FormatJobScope::Client(client), tag, command)
    }
}

/// Named forwarders to a cached format job's module-private lifecycle state, its retirement step, its crate-private
/// accessors and the crate-private client detach.
pub mod format_job {
    use crate::format::jobs::OwnedFormatBytes;
    use crate::format::{FormatBorrow, FormatJob};
    use crate::kernel::model_key::ClientKey;

    pub use crate::format::test_hooks::{is_idle, retire_format_job, retiring_job, running_job, set_running};

    /// `format_lost_client`.
    pub fn format_lost_client(formats: FormatBorrow<'_>, client: ClientKey) {
        crate::format::format_lost_client(formats, client);
    }

    /// `FormatJob::client`.
    pub fn client(job: &FormatJob) -> Option<ClientKey> {
        job.client()
    }

    /// `FormatJob::set_client`.
    pub fn set_client(job: &mut FormatJob, client: Option<ClientKey>) {
        job.set_client(client);
    }

    /// `FormatJob::last`.
    pub fn last(job: &FormatJob) -> i64 {
        job.last()
    }

    /// `FormatJob::set_last`.
    pub fn set_last(job: &mut FormatJob, last: i64) {
        job.set_last(last);
    }

    /// `FormatJob::out`.
    pub fn out(job: &FormatJob) -> &Option<OwnedFormatBytes> {
        job.out()
    }

    /// `FormatJob::updated`.
    pub fn updated(job: &FormatJob) -> bool {
        job.updated()
    }

    /// `FormatJob::set_updated`.
    pub fn set_updated(job: &mut FormatJob, updated: bool) {
        job.set_updated(updated);
    }

    /// `FormatJob::status`.
    pub fn status(job: &FormatJob) -> bool {
        job.status()
    }

    /// `FormatJob::set_status`.
    pub fn set_status(job: &mut FormatJob, status: bool) {
        job.set_status(status);
    }
}

/// Named forwarder to the crate-private request-serial constructor.
pub mod start_request_id {
    use crate::format::StartRequestId;

    /// `StartRequestId::new`.
    pub fn new(raw: u64) -> Option<StartRequestId> {
        StartRequestId::new(raw)
    }
}

/// Named forwarder to the start FIFO's crate-private admission step.
pub mod format_start_state {
    use crate::format::StartRequestId;
    use crate::format::format_start_state::{FormatStartState, PendingEnqueueError as Refusal};
    use crate::kernel::model_key::FormatJobKey;
    use crate::runtime::pending_work::PendingWork;

    /// The crate-private `format_start_state::PendingEnqueueError`, variant for variant, so that tests outside the
    /// crate can name the refusal they expect.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum PendingEnqueueError {
        IdentifierExhausted,
        ShuttingDown,
    }

    /// `FormatStartState::try_enqueue`, its refusal mapped to the variant of the same name.
    pub fn try_enqueue(
        state: &FormatStartState,
        job: FormatJobKey,
        pending: &PendingWork,
    ) -> std::result::Result<StartRequestId, PendingEnqueueError> {
        match state.try_enqueue(job, pending) {
            Ok(id) => Ok(id),
            Err(Refusal::IdentifierExhausted) => Err(PendingEnqueueError::IdentifierExhausted),
            Err(Refusal::ShuttingDown) => Err(PendingEnqueueError::ShuttingDown),
        }
    }
}

/// Named forwarders to the module-private builtin producers and screen counts.
pub mod callbacks {
    pub use crate::format::test_hooks::{history_counts, string_builtin};
}

/// An idle job built through the same constructor as the expansion cache.
pub(super) fn format_job_registry_fixture() -> FormatJob {
    FormatJob::new(
        None,
        OwnedFormatBytes::from_payload(b"printf old"),
        OwnedFormatBytes::from_payload(b"printf old"),
    )
}

/// Inserts that idle job into the role scope under `printf old`, as the expansion cache indexes a new command.
///
/// # Panics
/// Panics if the role scope already caches `printf old`.
pub fn insert_idle_job(formats: FormatBorrow<'_>) -> FormatJobKey {
    let job = format_job_registry_fixture();
    let inserted = formats
        .jobs()
        .with_registry_mut(|jobs| {
            jobs.try_insert_format_job(FormatJobScope::Role, FormatTag::None, b"printf old".to_vec(), job)
        });
    match inserted {
        Ok(key) => key,
        Err(_) => panic!("format job fixture insertion failed"),
    }
}

/// A callback source with an independent counter for each test.
#[cfg(test)]
pub(super) struct LazySource {
    calls: AtomicUsize,
    value: Option<&'static [u8]>,
}

#[cfg(test)]
impl LazySource {
    pub(super) const fn new(value: Option<&'static [u8]>) -> Self {
        Self {
            calls: AtomicUsize::new(0),
            value,
        }
    }

    pub(super) fn produce(&self) -> Option<BString> {
        self.calls
            .fetch_add(1, Ordering::SeqCst);
        self.value
            .map(BString::from)
    }

    pub(super) fn calls(&self) -> usize {
        self.calls
            .load(Ordering::SeqCst)
    }
}

/// Reruns `test` in a child per time zone, unless this process is that child; returns the child's zone.
#[cfg(test)]
pub(super) fn timezone_test(test: &str, zones: &[&str]) -> Option<String> {
    if let Ok(zone) = std::env::var("SOMA_FORMAT_TIME_ZONE") {
        return Some(zone);
    }
    for zone in zones {
        let output = ChildTest::new(test)
            .env("TZ", zone)
            .env("LC_ALL", "C")
            .env("SOMA_FORMAT_TIME_ZONE", zone)
            .output();
        assert!(
            output
                .status
                .success(),
            "{zone}: {output:?}"
        );
    }
    None
}
