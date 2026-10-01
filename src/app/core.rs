#![allow(unsafe_code)]

use std::cell::{Cell, OnceCell, RefCell, RefMut};
use std::collections::{TryReserveError, VecDeque};
use std::fs::File;
use std::marker::PhantomData;
use std::num::NonZeroU64;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::{Arc, Weak};
use std::task::{Context, Poll, Waker};

use bstr::BString;
use tokio::time::Instant;

use crate::app::client::ClientRole;
use crate::app::paste::PasteStore;
use crate::config::options::OptionStore;
use crate::environment::Environment;
use crate::mux::model::{
    ClientFileKey, ClientKey, FormatJobKey, ModelRegistry, PaneKey, SessionKey, WinLinkKey,
};
use crate::platform::libc_bindings::timeval;
use crate::process::job::JobRequest;
use crate::runtime::deadline::{
    DeadlineDispatchOrder, DeadlineKind, DeadlineOwner, DeadlineRegistrationError, DeadlineRevision, Deadlines,
    InputDeadlineOwner,
};
use crate::terminal::input::{INPUT_BUF_DEFAULT_SIZE, InputContexts, InputParser};
use crate::terminal::tty_term::TermCaps;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum DeferredFree {
    Client(ClientKey),
    Pane(PaneKey),
    Session(SessionKey),
    WinLink(WinLinkKey),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(transparent)]
pub(crate) struct StartRequestId(NonZeroU64);

impl StartRequestId {
    pub(crate) const fn get(self) -> u64 {
        self.0
            .get()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct FormatStartRequest {
    pub(crate) id: StartRequestId,
    pub(crate) job: FormatJobKey,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PendingEnqueueError {
    IdentifierExhausted,
    ShuttingDown,
    StorageUnavailable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum FileStreamAllocationError {
    Exhausted,
}

struct TurnQueue<T> {
    entries: VecDeque<T>,
    #[cfg(test)]
    fail_next_push: bool,
}

impl<T> Default for TurnQueue<T> {
    fn default() -> Self {
        Self {
            entries: VecDeque::new(),
            #[cfg(test)]
            fail_next_push: false,
        }
    }
}

impl<T> TurnQueue<T> {
    fn try_push(&mut self, entry: T) -> Result<(), TryReserveError> {
        #[cfg(test)]
        if std::mem::take(&mut self.fail_next_push) {
            return Err(allocation_failure_for_test());
        }
        self.entries
            .try_reserve(1)?;
        self.entries
            .push_back(entry);
        Ok(())
    }

    fn turn_cutoff(&self, budget: usize) -> usize {
        self.entries
            .len()
            .min(budget)
    }

    fn pop_before_cutoff(&mut self, remaining: &mut usize) -> Option<T> {
        if *remaining == 0 {
            return None;
        }
        let entry = self
            .entries
            .pop_front()?;
        *remaining -= 1;
        Some(entry)
    }

    fn has_pending(&self) -> bool {
        !self
            .entries
            .is_empty()
    }

    #[cfg(test)]
    fn fail_next_push_for_test(&mut self) {
        self.fail_next_push = true;
    }
}

type DeferredFreeQueue = TurnQueue<DeferredFree>;
type FileDoneQueue = TurnQueue<ClientFileKey>;
type FormatStartQueue = TurnQueue<FormatStartRequest>;
type JobRequestQueue = TurnQueue<JobRequest>;

struct TerminalState {
    terms: RefCell<Vec<NonNull<TermCaps>>>,
    tty_log: RefCell<Option<File>>,
    input_buffer_size: Cell<usize>,
}

impl TerminalState {
    fn new() -> Self {
        Self {
            terms: RefCell::new(Vec::new()),
            tty_log: RefCell::new(None),
            input_buffer_size: Cell::new(INPUT_BUF_DEFAULT_SIZE),
        }
    }
}

thread_local! {
    static CURRENT_CORE: Cell<Option<CoreHandle>> = const { Cell::new(None) };
}

/// Returns the core bound to the current role thread.
///
/// Callers with an `IoContext`, `CoreHandle`, or model handle must use that
/// explicit context instead. Reaching this adapter without a bound role root is
/// a lifecycle wiring error.
pub(crate) fn current_core() -> CoreHandle {
    CURRENT_CORE.with(|current| {
        current
            .get()
            .expect("current role core is not installed on this thread")
    })
}

struct CurrentCoreBinding {
    handle: CoreHandle,
    bound: bool,
    not_send_sync: PhantomData<Rc<()>>,
}

impl CurrentCoreBinding {
    fn install(handle: CoreHandle) -> Self {
        CURRENT_CORE.with(|current| {
            assert!(
                current
                    .get()
                    .is_none(),
                "current role core is already installed on this thread"
            );
            current.set(Some(handle));
        });
        Self {
            handle,
            bound: true,
            not_send_sync: PhantomData,
        }
    }

    fn unbind(&mut self) {
        assert!(self.bound, "current role core is already unbound");
        CURRENT_CORE.with(|current| {
            assert_eq!(current.get(), Some(self.handle), "current role core binding does not match its owner");
            current.set(None);
        });
        self.bound = false;
    }

    fn rebind(&mut self) {
        assert!(!self.bound, "current role core is already bound");
        CURRENT_CORE.with(|current| {
            assert!(
                current
                    .get()
                    .is_none(),
                "current role core is already installed on this thread"
            );
            current.set(Some(self.handle));
        });
        self.bound = true;
    }
}

impl Drop for CurrentCoreBinding {
    fn drop(&mut self) {
        if self.bound {
            self.unbind();
        }
    }
}

/// Owns one stable role root together with its current-thread binding.
pub(crate) struct CoreOwner {
    // Fields drop in declaration order: unbind before destroying the root.
    binding: CurrentCoreBinding,
    state: Arc<CoreState>,
}

impl CoreOwner {
    // The root is shared through `Arc` so holders outside it can keep it without
    // raw handles and the ownership shape survives the planned move to threads;
    // until its interior cells are thread-safe it stays on its role thread.
    #[allow(clippy::arc_with_non_send_sync)]
    pub(super) fn new() -> Self {
        let state = CoreState::shared();
        let binding = CurrentCoreBinding::install(state.handle());
        Self {
            binding,
            state,
        }
    }

    /// Keeps the root alive for a role future that also mutably drives its owner.
    pub(crate) fn shared_state(&self) -> Arc<CoreState> {
        Arc::clone(&self.state)
    }

    pub(super) fn unbind_for_fork(&mut self) {
        self.binding
            .unbind();
    }

    pub(super) fn rebind_after_fork(&mut self) {
        self.binding
            .rebind();
    }
}

impl std::ops::Deref for CoreOwner {
    type Target = CoreState;

    fn deref(&self) -> &Self::Target {
        &self.state
    }
}

impl Drop for CoreOwner {
    fn drop(&mut self) {
        // Cleanup may re-enter the root, so it precedes the last strong release.
        self.state
            .release_event_cleanups();
    }
}

#[cfg(test)]
pub(crate) fn test_core() -> CoreOwner {
    CoreOwner::new()
}

pub(crate) struct CoreState {
    cleanup: Weak<CoreState>,
    hook_monitor_cleanups: crate::events::hooks::HookMonitorCleanups,
    registry: RefCell<ModelRegistry>,
    #[cfg(test)]
    registry_accesses: Cell<u64>,
    deadlines: RefCell<Deadlines>,
    input_contexts: RefCell<InputContexts>,
    deferred_free: RefCell<DeferredFreeQueue>,
    file_done: RefCell<FileDoneQueue>,
    format_start: RefCell<FormatStartQueue>,
    job_requests: RefCell<JobRequestQueue>,
    pending_work_waker: RefCell<Option<Waker>>,
    next_deadline_order: Cell<u32>,
    next_input_owner: Cell<u64>,
    next_mode_instance: Cell<u64>,
    next_file_stream: Cell<Option<i32>>,
    next_format_start_request: Cell<Option<StartRequestId>>,
    shutting_down: Cell<bool>,
    role_deadline_orders: [Cell<Option<DeadlineDispatchOrder>>; 3],
    server: crate::app::server::ServerState,
    cfg_client: Cell<Option<ClientKey>>,
    global_options: RefCell<Box<OptionStore>>,
    global_session_options: RefCell<Box<OptionStore>>,
    global_window_options: RefCell<Box<OptionStore>>,
    global_environment: RefCell<Environment>,
    start_time: Cell<timeval>,
    socket_path: RefCell<BString>,
    home: OnceCell<BString>,
    client_role: OnceCell<ClientRole>,
    paste_store: RefCell<PasteStore>,
    config: crate::config::cfg::ConfigState,
    key_bindings: crate::config::key_bindings::KeyBindings,
    alerts: crate::mux::alerts::AlertState,
    terminal: TerminalState,
    event_registry: RefCell<crate::events::EventRegistry>,
    wait_for: RefCell<crate::command::cmd_wait_for::WaitForState>,
    utf8_state: Rc<crate::terminal::utf8::Utf8State>,
    style_hyperlinks: crate::terminal::style::StyleHyperlinkStore,
    hyperlink_store: Rc<RefCell<crate::terminal::hyperlinks::HyperlinkStore>>,
    command_state: crate::command::cmd_queue::CommandState,
    prompt_history: crate::ui::prompt_history::PromptHistory,
}

impl CoreState {
    pub(crate) fn new() -> Self {
        let hyperlink_store = Rc::new(RefCell::new(crate::terminal::hyperlinks::HyperlinkStore::new()));
        let style_hyperlinks =
            crate::terminal::style::StyleHyperlinkStore::with_store(Rc::clone(&hyperlink_store));
        Self {
            cleanup: Weak::new(),
            hook_monitor_cleanups: crate::events::hooks::HookMonitorCleanups::default(),
            registry: RefCell::new(ModelRegistry::new()),
            #[cfg(test)]
            registry_accesses: Cell::new(0),
            deadlines: RefCell::new(Deadlines::default()),
            input_contexts: RefCell::new(InputContexts::default()),
            deferred_free: RefCell::new(DeferredFreeQueue::default()),
            file_done: RefCell::new(FileDoneQueue::default()),
            format_start: RefCell::new(FormatStartQueue::default()),
            job_requests: RefCell::new(JobRequestQueue::default()),
            pending_work_waker: RefCell::new(None),
            next_deadline_order: Cell::new(1),
            next_input_owner: Cell::new(1),
            next_mode_instance: Cell::new(1),
            next_file_stream: Cell::new(Some(3)),
            next_format_start_request: Cell::new(StartRequestId::new(1)),
            shutting_down: Cell::new(false),
            role_deadline_orders: std::array::from_fn(|_| Cell::new(None)),
            server: crate::app::server::ServerState::new(),
            cfg_client: Cell::new(None),
            global_options: RefCell::new(Box::new(OptionStore::new_global())),
            global_session_options: RefCell::new(Box::new(OptionStore::new_global())),
            global_window_options: RefCell::new(Box::new(OptionStore::new_global())),
            global_environment: RefCell::new(Environment::default()),
            start_time: Cell::new(timeval {
                tv_sec: 0,
                tv_usec: 0,
            }),
            socket_path: RefCell::new(BString::default()),
            home: OnceCell::new(),
            client_role: OnceCell::new(),
            paste_store: RefCell::new(PasteStore::default()),
            config: crate::config::cfg::ConfigState::new(),
            key_bindings: crate::config::key_bindings::KeyBindings::new(),
            alerts: crate::mux::alerts::AlertState::default(),
            terminal: TerminalState::new(),
            event_registry: RefCell::new(crate::events::EventRegistry::default()),
            wait_for: RefCell::new(crate::command::cmd_wait_for::WaitForState::default()),
            utf8_state: Rc::default(),
            style_hyperlinks,
            hyperlink_store,
            command_state: crate::command::cmd_queue::CommandState::new(),
            prompt_history: crate::ui::prompt_history::PromptHistory::new(),
        }
    }

    /// Owns a stable root whose independent cleanup tokens can detect its final release.
    #[allow(clippy::arc_with_non_send_sync)]
    pub(crate) fn shared() -> Arc<Self> {
        Arc::new_cyclic(|cleanup| {
            let mut state = Self::new();
            state.cleanup = cleanup.clone();
            state
        })
    }

    /// A non-owning token for destructors, never a substitute for a borrowed root.
    pub(crate) fn cleanup_token(&self) -> Weak<Self> {
        self.cleanup
            .clone()
    }

    pub(super) fn release_event_cleanups(&self) {
        self.hook_monitor_cleanups
            .release(self);
        // Captured payloads drop outside the registry borrow while the owner is strong.
        let registry = self.with_event_registry(std::mem::take);
        drop(registry);
    }

    pub(crate) fn hook_monitor_cleanups(&self) -> &crate::events::hooks::HookMonitorCleanups {
        &self.hook_monitor_cleanups
    }

    pub(crate) fn handle(&self) -> CoreHandle {
        CoreHandle {
            state: NonNull::from(self),
            not_send_sync: PhantomData,
        }
    }

    /// Installs the client-process state after connection selects the client role.
    pub(crate) fn install_client_role(&self, client_role: ClientRole) {
        assert!(
            self.client_role
                .set(client_role)
                .is_ok(),
            "client role is already installed"
        );
    }

    pub(crate) fn global_options(&self) -> &RefCell<Box<OptionStore>> {
        &self.global_options
    }

    pub(crate) fn global_session_options(&self) -> &RefCell<Box<OptionStore>> {
        &self.global_session_options
    }

    pub(crate) fn global_window_options(&self) -> &RefCell<Box<OptionStore>> {
        &self.global_window_options
    }

    pub(crate) fn global_environment(&self) -> &RefCell<Environment> {
        &self.global_environment
    }
}

impl CoreState {
    pub(crate) fn start_time(&self) -> timeval {
        self.start_time
            .get()
    }

    pub(crate) fn set_start_time(&self, start_time: timeval) {
        self.start_time
            .set(start_time);
    }

    pub(crate) fn socket_path(&self) -> BString {
        self.socket_path
            .borrow()
            .clone()
    }

    pub(crate) fn set_socket_path(&self, socket_path: BString) {
        *self
            .socket_path
            .borrow_mut() = socket_path;
    }

    pub(crate) fn cached_home(&self) -> Option<BString> {
        self.home
            .get()
            .cloned()
    }

    pub(crate) fn cache_home(&self, home: BString) {
        self.home
            .get_or_init(|| home);
    }

    pub(crate) fn with_client_role<R>(&self, use_role: impl FnOnce(&ClientRole) -> R) -> R {
        let client_role = self
            .client_role
            .get()
            .expect("client role is not installed");
        use_role(client_role)
    }

    /// Runs one short paste-store operation without retaining its borrow.
    pub(crate) fn with_paste_store<R>(&self, use_store: impl FnOnce(&mut PasteStore) -> R) -> R {
        use_store(
            &mut self
                .paste_store
                .borrow_mut(),
        )
    }

    pub(crate) fn with_alert_state<R>(&self, use_state: impl FnOnce(&crate::mux::alerts::AlertState) -> R) -> R {
        use_state(&self.alerts)
    }

    /// The closure must finish before an event callback or sink drop runs.
    pub(crate) fn with_event_registry<R>(
        &self,
        use_registry: impl FnOnce(&mut crate::events::EventRegistry) -> R,
    ) -> R {
        use_registry(
            &mut self
                .event_registry
                .borrow_mut(),
        )
    }

    /// The closure must finish before continuing queue items or removing sinks.
    pub(crate) fn with_wait_for<R>(
        &self,
        use_state: impl FnOnce(&mut crate::command::cmd_wait_for::WaitForState) -> R,
    ) -> R {
        use_state(
            &mut self
                .wait_for
                .borrow_mut(),
        )
    }

    pub(crate) fn server_state(&self) -> &crate::app::server::ServerState {
        &self.server
    }

    pub(crate) fn with_server_state<R>(
        &self,
        use_state: impl FnOnce(&crate::app::server::ServerState) -> R,
    ) -> R {
        use_state(&self.server)
    }

    pub(crate) fn cfg_client(&self) -> Option<ClientKey> {
        self.cfg_client
            .get()
    }

    pub(crate) fn set_cfg_client(&self, client: Option<ClientKey>) {
        self.cfg_client
            .set(client);
    }

    pub(crate) fn with_config_state<R>(
        &self,
        use_state: impl FnOnce(&crate::config::cfg::ConfigState) -> R,
    ) -> R {
        use_state(&self.config)
    }

    pub(crate) fn with_key_bindings<R>(
        &self,
        use_bindings: impl FnOnce(&crate::config::key_bindings::KeyBindings) -> R,
    ) -> R {
        use_bindings(&self.key_bindings)
    }

    /// Borrows this role's key tables without an implicit thread root.
    pub(crate) fn key_bindings(&self) -> &crate::config::key_bindings::KeyBindings {
        &self.key_bindings
    }

    pub(crate) fn register_term(&self, term: NonNull<TermCaps>) {
        self.terminal
            .terms
            .borrow_mut()
            .push(term);
    }

    pub(crate) fn deregister_term(&self, term: NonNull<TermCaps>) {
        self.terminal
            .terms
            .borrow_mut()
            .retain(|registered| *registered != term);
    }

    pub(crate) fn terms_newest_first(&self) -> Vec<NonNull<TermCaps>> {
        self.terminal
            .terms
            .borrow()
            .iter()
            .rev()
            .copied()
            .collect()
    }

    pub(crate) fn set_tty_log(&self, log: Option<File>) {
        *self
            .terminal
            .tty_log
            .borrow_mut() = log;
    }

    /// The tty debug log cell, for output contexts that must borrow it only after the queue/discard
    /// decision (blocked bytes never touch the log).
    pub(crate) fn tty_log(&self) -> &RefCell<Option<File>> {
        &self
            .terminal
            .tty_log
    }

    pub(crate) fn input_buffer_size(&self) -> usize {
        self.terminal
            .input_buffer_size
            .get()
    }

    pub(crate) fn set_input_buffer_size(&self, buffer_size: usize) {
        self.terminal
            .input_buffer_size
            .set(buffer_size);
    }

    /// The role-local character registry shared by terminal grids and text helpers.
    pub(crate) fn utf8(&self) -> &Rc<crate::terminal::utf8::Utf8State> {
        &self.utf8_state
    }

    pub(crate) fn hyperlink_store(&self) -> Rc<RefCell<crate::terminal::hyperlinks::HyperlinkStore>> {
        Rc::clone(&self.hyperlink_store)
    }

    pub(crate) fn with_style_hyperlinks<R>(
        &self,
        use_store: impl FnOnce(&crate::terminal::style::StyleHyperlinkStore) -> R,
    ) -> R {
        use_store(&self.style_hyperlinks)
    }

    pub(crate) fn with_command_state<R>(
        &self,
        use_state: impl FnOnce(&crate::command::cmd_queue::CommandState) -> R,
    ) -> R {
        use_state(&self.command_state)
    }

    pub(crate) fn command_state(&self) -> &crate::command::cmd_queue::CommandState {
        &self.command_state
    }

    pub(crate) fn with_prompt_history<R>(
        &self,
        use_history: impl FnOnce(&crate::ui::prompt_history::PromptHistory) -> R,
    ) -> R {
        use_history(&self.prompt_history)
    }

    /// Runs one short shared registry operation.
    pub(crate) fn with_registry<R>(&self, use_registry: impl FnOnce(&ModelRegistry) -> R) -> R {
        #[cfg(test)]
        self.registry_accesses
            .set(
                self.registry_accesses
                    .get()
                    + 1,
            );
        // A nested read hides a lookup that can later become a write.
        debug_assert!(
            self.registry
                .try_borrow_mut()
                .is_ok(),
            "nested registry access"
        );
        let registry = self
            .registry
            .borrow();
        use_registry(&registry)
    }

    /// Runs one short exclusive registry operation.
    pub(crate) fn with_registry_mut<R>(&self, use_registry: impl FnOnce(&mut ModelRegistry) -> R) -> R {
        #[cfg(test)]
        self.registry_accesses
            .set(
                self.registry_accesses
                    .get()
                    + 1,
            );
        let mut registry = self
            .registry
            .borrow_mut();
        use_registry(&mut registry)
    }

    #[cfg(test)]
    pub(crate) fn registry_accesses(&self) -> u64 {
        self.registry_accesses
            .get()
    }

    pub(crate) fn sessions(&self) -> crate::mux::session::Sessions<'_> {
        crate::mux::session::Sessions::new(self)
    }

    pub(crate) fn session_groups(&self) -> crate::mux::session::SessionGroups<'_> {
        crate::mux::session::SessionGroups::new(self)
    }

    pub(crate) fn windows(&self) -> crate::mux::window::Windows<'_> {
        crate::mux::window::Windows::new(self)
    }

    pub(crate) fn panes(&self) -> crate::mux::window::Panes<'_> {
        crate::mux::window::Panes::new(self)
    }

    pub(crate) fn modes(&self) -> crate::mux::window::Modes<'_> {
        crate::mux::window::Modes::new(self)
    }

    pub(crate) fn client_files(&self) -> crate::app::file::ClientFiles<'_> {
        crate::app::file::ClientFiles::new(self)
    }

    pub(crate) fn control_clients(&self) -> crate::control::ControlClients<'_> {
        crate::control::ControlClients::new(self)
    }

    pub(crate) fn events(&self) -> crate::events::Events<'_> {
        crate::events::Events::new(self)
    }

    pub(crate) fn server_acl(&self) -> crate::app::server_acl::ServerAcl<'_> {
        crate::app::server_acl::ServerAcl::new(self)
    }

    pub(crate) fn command_queues(&self) -> crate::command::command_queues::CommandQueues<'_> {
        crate::command::command_queues::CommandQueues::new(self)
    }

    pub(crate) fn wait_channels(&self) -> crate::command::wait_channels::WaitChannels<'_> {
        crate::command::wait_channels::WaitChannels::new(self)
    }

    pub(crate) fn prompt_history(&self) -> crate::ui::prompt_history_view::PromptHistoryView<'_> {
        crate::ui::prompt_history_view::PromptHistoryView::new(self)
    }

    pub(crate) fn status_line(&self) -> crate::ui::status_view::StatusView<'_> {
        crate::ui::status_view::StatusView::new(self)
    }

    /// Reports whether shutdown has drained both registry-owned async domains.
    pub(super) fn file_and_format_owners_empty(&self) -> bool {
        self.with_registry(|registry| {
            registry
                .client_file_keys_all()
                .next()
                .is_none()
                && registry
                    .format_job_keys_all()
                    .next()
                    .is_none()
        })
    }

    /// Allocates the next role-local file stream in the legacy `[3, i32::MAX]` range.
    pub(crate) fn allocate_file_stream(&self) -> Result<i32, FileStreamAllocationError> {
        let stream = self
            .next_file_stream
            .get()
            .ok_or(FileStreamAllocationError::Exhausted)?;
        self.next_file_stream
            .set(stream.checked_add(1));
        Ok(stream)
    }

    /// Allocates a mode identity which is never reused within this role.
    pub(crate) fn allocate_mode_instance(
        &self,
    ) -> Result<crate::runtime::deadline::ModeInstance, DeadlineRegistrationError> {
        let value = self
            .next_mode_instance
            .get();
        let next = value
            .checked_add(1)
            .ok_or(DeadlineRegistrationError::RevisionExhausted)?;
        let instance = crate::runtime::deadline::ModeInstance::new(value)
            .ok_or(DeadlineRegistrationError::RevisionExhausted)?;
        self.next_mode_instance
            .set(next);
        Ok(instance)
    }

    /// Returns the role owner's persistent rank for one of its three deadlines.
    pub(crate) fn role_deadline_order(
        &self,
        kind: DeadlineKind,
    ) -> Result<DeadlineDispatchOrder, DeadlineRegistrationError> {
        let index = match kind {
            DeadlineKind::ServerTidy => 0,
            DeadlineKind::Redraw => 1,
            DeadlineKind::AlertsDispatch => 2,
            _ => return Err(DeadlineRegistrationError::InvalidOwner),
        };
        if let Some(order) = self.role_deadline_orders[index].get() {
            return Ok(order);
        }
        let order = self.allocate_deadline_order()?;
        self.role_deadline_orders[index].set(Some(order));
        Ok(order)
    }

    /// Allocates a stable tie-break rank retained across disarm and rearm.
    pub(crate) fn allocate_deadline_order(&self) -> Result<DeadlineDispatchOrder, DeadlineRegistrationError> {
        let rank = self
            .next_deadline_order
            .get();
        let next = rank
            .checked_add(1)
            .ok_or(DeadlineRegistrationError::RevisionExhausted)?;
        let order = DeadlineDispatchOrder::new(rank).ok_or(DeadlineRegistrationError::RevisionExhausted)?;
        self.next_deadline_order
            .set(next);
        Ok(order)
    }

    /// Registers one live parser and allocates its stable deadline identity.
    pub(crate) fn try_register_input_context(
        &self,
        context: NonNull<InputParser>,
    ) -> Result<(InputDeadlineOwner, [DeadlineDispatchOrder; 2]), DeadlineRegistrationError> {
        let value = self
            .next_input_owner
            .get();
        let next = value
            .checked_add(1)
            .ok_or(DeadlineRegistrationError::RevisionExhausted)?;
        let owner = InputDeadlineOwner::new(value).ok_or(DeadlineRegistrationError::RevisionExhausted)?;
        let orders = [self.allocate_deadline_order()?, self.allocate_deadline_order()?];
        self.input_contexts
            .borrow_mut()
            .try_register(owner, context)?;
        self.next_input_owner
            .set(next);
        Ok((owner, orders))
    }

    /// Borrows one live parser exclusively without retaining the input registry borrow.
    pub(crate) fn with_input_parser<R>(
        &self,
        owner: InputDeadlineOwner,
        access: impl FnOnce(&mut InputParser) -> R,
    ) -> Option<R> {
        let context = self
            .input_contexts
            .borrow()
            .context(owner)?;
        let mut context = context
            .try_borrow_mut()
            .expect("input parser already borrowed");
        // SAFETY: registration pins the parser's address until removal, which rejects an active
        // access. The per-parser borrow excludes nested dispatch and the reference cannot escape.
        Some(access(unsafe { context.as_mut() }))
    }

    /// Disarms and unregisters a parser before its allocation is freed.
    pub(crate) fn remove_input_context(&self, owner: InputDeadlineOwner) -> bool {
        self.deadlines
            .borrow_mut()
            .remove_owner(DeadlineOwner::Input(owner));
        self.input_contexts
            .borrow_mut()
            .remove(owner)
    }

    #[cfg(test)]
    pub(crate) fn input_context_count(&self) -> usize {
        self.input_contexts
            .borrow()
            .len()
    }

    #[cfg(test)]
    pub(crate) fn deadline_count(&self) -> usize {
        self.deadlines
            .borrow()
            .len()
    }

    #[cfg(test)]
    pub(crate) fn pop_due_for_test(&self, now: Instant) -> Option<crate::runtime::deadline::DueDeadline> {
        let mut deadlines = self
            .deadlines
            .borrow_mut();
        let cutoff = deadlines.revision_cutoff();
        deadlines.pop_due(now, cutoff)
    }

    pub(super) fn deadlines_mut(&self) -> RefMut<'_, Deadlines> {
        self.deadlines
            .borrow_mut()
    }

    pub(crate) fn try_defer_free(&self, deferred: DeferredFree) -> Result<(), TryReserveError> {
        self.deferred_free
            .borrow_mut()
            .try_push(deferred)?;
        self.wake_pending_work();
        Ok(())
    }

    pub(super) fn deferred_free_turn_cutoff(&self, budget: usize) -> usize {
        self.deferred_free
            .borrow()
            .turn_cutoff(budget)
    }

    pub(super) fn pop_deferred_free(&self, remaining: &mut usize) -> Option<DeferredFree> {
        self.deferred_free
            .borrow_mut()
            .pop_before_cutoff(remaining)
    }

    pub(super) fn file_done_turn_cutoff(&self, budget: usize) -> usize {
        self.file_done
            .borrow()
            .turn_cutoff(budget)
    }

    pub(super) fn pop_file_done(&self, remaining: &mut usize) -> Option<ClientFileKey> {
        self.file_done
            .borrow_mut()
            .pop_before_cutoff(remaining)
    }

    pub(super) fn format_start_turn_cutoff(&self, budget: usize) -> usize {
        self.format_start
            .borrow()
            .turn_cutoff(budget)
    }

    pub(super) fn pop_format_start(&self, remaining: &mut usize) -> Option<FormatStartRequest> {
        self.format_start
            .borrow_mut()
            .pop_before_cutoff(remaining)
    }

    pub(super) fn job_request_turn_cutoff(&self, budget: usize) -> usize {
        self.job_requests
            .borrow()
            .turn_cutoff(budget)
    }

    pub(super) fn pop_job_request(&self, remaining: &mut usize) -> Option<JobRequest> {
        self.job_requests
            .borrow_mut()
            .pop_before_cutoff(remaining)
    }

    pub(crate) fn has_file_done(&self) -> bool {
        self.file_done
            .borrow()
            .has_pending()
    }

    pub(crate) fn has_format_start(&self) -> bool {
        self.format_start
            .borrow()
            .has_pending()
    }

    pub(crate) fn has_job_request(&self) -> bool {
        self.job_requests
            .borrow()
            .has_pending()
    }

    /// Queues exactly one terminal file completion by stable model identity.
    pub(crate) fn try_enqueue_file_done(&self, file: ClientFileKey) -> Result<(), PendingEnqueueError> {
        self.file_done
            .borrow_mut()
            .try_push(file)
            .map_err(|_| PendingEnqueueError::StorageUnavailable)?;
        self.wake_pending_work();
        Ok(())
    }

    /// Queues one format start with a role-local, monotonic request identity.
    pub(crate) fn try_enqueue_format_start(
        &self,
        job: FormatJobKey,
    ) -> Result<StartRequestId, PendingEnqueueError> {
        if self
            .shutting_down
            .get()
        {
            return Err(PendingEnqueueError::ShuttingDown);
        }
        let id = self
            .next_format_start_request
            .get()
            .ok_or(PendingEnqueueError::IdentifierExhausted)?;
        self.format_start
            .borrow_mut()
            .try_push(FormatStartRequest {
                id,
                job,
            })
            .map_err(|_| PendingEnqueueError::StorageUnavailable)?;
        self.next_format_start_request
            .set(
                id.get()
                    .checked_add(1)
                    .and_then(StartRequestId::new),
            );
        self.wake_pending_work();
        Ok(id)
    }

    pub(crate) fn try_enqueue_job_request(&self, request: JobRequest) -> Result<(), PendingEnqueueError> {
        self.job_requests
            .borrow_mut()
            .try_push(request)
            .map_err(|_| PendingEnqueueError::StorageUnavailable)?;
        self.wake_pending_work();
        Ok(())
    }

    pub(crate) fn begin_shutdown(&self) {
        self.shutting_down
            .set(true);
        self.wake_pending_work();
    }

    pub(crate) fn is_shutting_down(&self) -> bool {
        self.shutting_down
            .get()
    }

    /// Arms or resets one deadline immediately.
    pub(crate) fn try_arm(
        &self,
        owner: DeadlineOwner,
        kind: DeadlineKind,
        order: DeadlineDispatchOrder,
        at: Instant,
    ) -> Result<DeadlineRevision, DeadlineRegistrationError> {
        self.deadlines
            .borrow_mut()
            .try_register(owner, kind, order, at)
    }

    /// Disarms one deadline immediately.
    pub(crate) fn disarm(&self, owner: DeadlineOwner, kind: DeadlineKind) -> bool {
        self.deadlines
            .borrow_mut()
            .cancel(owner, kind)
    }

    /// Removes every deadline for an owner immediately.
    pub(crate) fn remove_deadline_owner(&self, owner: DeadlineOwner) -> usize {
        self.deadlines
            .borrow_mut()
            .remove_owner(owner)
    }

    /// Reports whether one deadline is currently armed.
    pub(crate) fn is_armed(&self, owner: DeadlineOwner, kind: DeadlineKind) -> bool {
        self.deadlines
            .borrow()
            .is_armed(owner, kind)
    }

    pub(super) fn poll_pending_work(&self, context: &mut Context<'_>) -> Poll<()> {
        if self.has_file_done() || self.has_format_start() || self.has_job_request() {
            return Poll::Ready(());
        }
        let mut waker = self
            .pending_work_waker
            .borrow_mut();
        if !waker
            .as_ref()
            .is_some_and(|registered| registered.will_wake(context.waker()))
        {
            *waker = Some(
                context
                    .waker()
                    .clone(),
            );
        }
        Poll::Pending
    }

    fn wake_pending_work(&self) {
        if let Some(waker) = self
            .pending_work_waker
            .borrow_mut()
            .take()
        {
            waker.wake();
        }
    }
}

/// Opaque, non-owning access to the role-owned core state.
///
/// The pointed-to `CoreState` stays in one stable allocation while its role
/// owner is alive, including while its driver performs orderly shutdown.
/// The marker keeps handles local to the role thread.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(transparent)]
pub(crate) struct CoreHandle {
    state: NonNull<CoreState>,
    not_send_sync: PhantomData<Rc<()>>,
}

impl CoreHandle {
    /// Borrows the role root behind this non-owning handle.
    ///
    /// # Safety
    /// The originating role must remain alive on the current thread for the
    /// returned borrow, and callers must preserve each domain's aliasing rules.
    pub(crate) unsafe fn state<'a>(self) -> &'a CoreState {
        // SAFETY: the caller upholds this handle's liveness contract.
        self.state
            .as_ref()
    }
}

impl StartRequestId {
    const fn new(raw: u64) -> Option<Self> {
        match NonZeroU64::new(raw) {
            Some(raw) => Some(Self(raw)),
            None => None,
        }
    }
}

#[cfg(test)]
fn allocation_failure_for_test() -> TryReserveError {
    Vec::<u8>::new()
        .try_reserve(usize::MAX)
        .expect_err("capacity overflow must fail")
}

#[cfg(test)]
mod tests {
    use std::mem::{needs_drop, size_of};
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::task::{Context, Wake, Waker};

    use crate::runtime::slots::GenerationalKey;

    use super::*;

    fn client(slot: u32) -> ClientKey {
        ClientKey::from_parts(slot, 1).expect("test client key is nonzero")
    }

    fn session(slot: u32) -> SessionKey {
        SessionKey::from_parts(slot, 1).expect("test session key is nonzero")
    }

    fn pane(slot: u32) -> PaneKey {
        PaneKey::from_parts(slot, 1).expect("test pane key is nonzero")
    }

    fn file(slot: u32, generation: u32) -> ClientFileKey {
        ClientFileKey::from_parts(slot, generation).expect("test file key is nonzero")
    }

    fn format_job(slot: u32) -> FormatJobKey {
        FormatJobKey::from_parts(slot, 1).expect("test format job key is nonzero")
    }

    fn order(rank: u32) -> DeadlineDispatchOrder {
        DeadlineDispatchOrder::new(rank).expect("test dispatch rank is nonzero")
    }

    mod cleanup_tokens {
        use super::*;

        /// Given an explicitly shared root, when its role owner drops, then the shared root remains usable.
        #[test]
        fn shared_root_outlives_the_role_owner_without_a_thread_binding() {
            // Given
            let owner = test_core();
            let root = owner.shared_state();
            let handle = owner.handle();
            let cleanup = owner.cleanup_token();

            // When
            drop(owner);

            // Then
            assert_eq!(root.handle(), handle);
            assert!(
                cleanup
                    .upgrade()
                    .is_some(),
                "shared root lost its cleanup token"
            );
            drop(root);
            assert!(
                cleanup
                    .upgrade()
                    .is_none(),
                "cleanup token retained the root"
            );
        }

        /// Given a role root, when fork unbinds it, then cleanup still upgrades until owner release.
        #[test]
        fn fork_unbinding_does_not_invalidate_cleanup_tokens() {
            // Given
            let mut owner = test_core();
            let token = owner.cleanup_token();

            // When
            owner.unbind_for_fork();

            // Then
            let root = token
                .upgrade()
                .expect("fork unbinding invalidated the root");
            assert_eq!(root.handle(), owner.handle());
            drop(root);
            owner.rebind_after_fork();
            drop(owner);
            assert!(
                token
                    .upgrade()
                    .is_none(),
                "token kept the root alive"
            );
        }
    }

    /// Given a role owner, when its explicit root is read twice, then the stable handle is unchanged.
    #[test]
    fn test_core_keeps_the_stable_owner_for_its_scope() {
        // Given
        let owner = test_core();
        let root = owner.shared_state();

        // When / Then
        assert_eq!(root.handle(), owner.handle());
        assert_eq!(root.handle(), owner.handle());
    }

    /// Given a non-owning cleanup token, when its last root owner drops, then it no longer upgrades.
    #[test]
    fn cleanup_is_unavailable_after_role_owner_shutdown() {
        // Given
        let owner = test_core();
        let cleanup = owner.cleanup_token();
        assert_eq!(
            cleanup
                .upgrade()
                .unwrap()
                .handle(),
            owner.handle()
        );

        // When
        drop(owner);

        // Then
        assert!(
            cleanup
                .upgrade()
                .is_none(),
            "cleanup kept a shutdown root alive"
        );
    }

    /// Given a role scope that unwinds, when a replacement root is created, then the former root was released.
    #[test]
    fn test_core_releases_its_root_during_unwind() {
        // Given
        let cleanup = RefCell::new(None);

        // When
        let unwind = catch_unwind(AssertUnwindSafe(|| {
            let owner = test_core();
            let token = owner.cleanup_token();
            assert_eq!(
                token
                    .upgrade()
                    .unwrap()
                    .handle(),
                owner.handle()
            );
            *cleanup.borrow_mut() = Some(token);
            panic!("finish fixture scope through unwind");
        }));

        // Then
        assert!(unwind.is_err());
        let cleanup = cleanup
            .into_inner()
            .expect("unwinding role created a cleanup token");
        assert!(
            cleanup
                .upgrade()
                .is_none(),
            "unwind retained its root"
        );

        let replacement = test_core();
        let replacement_root = replacement
            .cleanup_token()
            .upgrade()
            .expect("replacement root is live");
        assert_eq!(replacement_root.handle(), replacement.handle());
    }

    #[test]
    fn installing_a_second_owner_is_a_wiring_error() {
        let _owner = test_core();
        let panic = catch_unwind(test_core);

        assert!(panic.is_err());
    }

    #[test]
    fn fork_handoff_unbinds_and_rebinds_the_same_owner() {
        let mut owner = test_core();
        let expected = owner.handle();

        owner.unbind_for_fork();
        assert_eq!(
            owner
                .cleanup_token()
                .upgrade()
                .unwrap()
                .handle(),
            expected
        );
        owner.rebind_after_fork();

        assert_eq!(owner.handle(), expected);
    }

    #[test]
    fn handle_is_copy_non_owning_and_stable_when_core_box_moves() {
        assert_eq!(size_of::<CoreHandle>(), size_of::<*mut CoreState>());
        assert!(!needs_drop::<CoreHandle>());

        let owner = Box::new(CoreState::new());
        let handle = owner.handle();
        let before = owner.with_registry_mut(std::ptr::from_mut);
        let moved_owner = owner;
        let after = moved_owner.with_registry_mut(std::ptr::from_mut);

        assert_eq!(before, after);
        assert_eq!(handle, moved_owner.handle());
    }

    #[cfg(debug_assertions)]
    #[test]
    fn shared_registry_access_rejects_nested_shared_access() {
        let core = CoreState::new();

        let panic = catch_unwind(AssertUnwindSafe(|| core.with_registry(|_| core.with_registry(|_| ()))));

        assert!(panic.is_err());
    }

    #[cfg(debug_assertions)]
    #[test]
    fn shared_registry_access_rejects_nested_mutable_access() {
        let core = CoreState::new();

        let panic = catch_unwind(AssertUnwindSafe(|| core.with_registry(|_| core.with_registry_mut(|_| ()))));

        assert!(panic.is_err());
    }

    #[cfg(debug_assertions)]
    #[test]
    fn mutable_registry_access_rejects_nested_shared_access() {
        let core = CoreState::new();

        let panic = catch_unwind(AssertUnwindSafe(|| core.with_registry_mut(|_| core.with_registry(|_| ()))));

        assert!(panic.is_err());
    }

    #[test]
    fn borrowed_root_removes_owner_deadlines_immediately() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let owner = Box::new(CoreState::new());
        let deadline_owner = DeadlineOwner::Client(client(1));
        let now = Instant::now();

        owner
            .try_arm(deadline_owner, DeadlineKind::ClientStatus, order(1), now)
            .unwrap();
        owner
            .try_arm(deadline_owner, DeadlineKind::ClientMessage, order(2), now)
            .unwrap();
        assert!(owner.is_armed(deadline_owner, DeadlineKind::ClientStatus));
        assert!(owner.disarm(deadline_owner, DeadlineKind::ClientStatus));
        assert!(!owner.is_armed(deadline_owner, DeadlineKind::ClientStatus));
        assert_eq!(owner.remove_deadline_owner(deadline_owner), 1);
        assert!(!owner.is_armed(deadline_owner, DeadlineKind::ClientMessage));
    }

    #[test]
    fn role_deadline_order_survives_disarm_and_is_not_shared() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let owner = Box::new(CoreState::new());
        let redraw = owner
            .role_deadline_order(DeadlineKind::Redraw)
            .unwrap();
        owner
            .try_arm(DeadlineOwner::Role, DeadlineKind::Redraw, redraw, Instant::now())
            .unwrap();
        assert!(owner.disarm(DeadlineOwner::Role, DeadlineKind::Redraw));
        assert_eq!(owner.role_deadline_order(DeadlineKind::Redraw), Ok(redraw));
        assert_ne!(
            owner
                .allocate_deadline_order()
                .unwrap(),
            redraw
        );
        assert_eq!(
            owner.role_deadline_order(DeadlineKind::WindowName),
            Err(DeadlineRegistrationError::InvalidOwner)
        );
    }

    #[test]
    fn late_shutdown_handle_has_no_owner_drop_work() {
        let handle = {
            let owner = Box::new(CoreState::new());
            owner.handle()
        };

        assert!(!needs_drop::<CoreHandle>());
        let _late_handle = handle;
    }

    #[test]
    fn deferred_free_cutoff_is_bounded_and_defers_new_entries() {
        let core = CoreState::new();
        core.try_defer_free(DeferredFree::Client(client(1)))
            .unwrap();
        core.try_defer_free(DeferredFree::Pane(pane(1)))
            .unwrap();
        core.try_defer_free(DeferredFree::Session(session(1)))
            .unwrap();

        let mut cutoff = core.deferred_free_turn_cutoff(1);
        assert_eq!(core.pop_deferred_free(&mut cutoff), Some(DeferredFree::Client(client(1))));
        core.try_defer_free(DeferredFree::Client(client(2)))
            .unwrap();
        assert_eq!(core.pop_deferred_free(&mut cutoff), None);

        let mut next_cutoff = core.deferred_free_turn_cutoff(64);
        assert_eq!(core.pop_deferred_free(&mut next_cutoff), Some(DeferredFree::Pane(pane(1))));
        assert_eq!(core.pop_deferred_free(&mut next_cutoff), Some(DeferredFree::Session(session(1))));
        assert_eq!(core.pop_deferred_free(&mut next_cutoff), Some(DeferredFree::Client(client(2))));
        assert_eq!(core.pop_deferred_free(&mut next_cutoff), None);
    }

    #[test]
    fn pending_queues_are_fifo_bounded_and_defer_reentrant_entries() {
        let core = CoreState::new();
        core.try_enqueue_file_done(file(1, 1))
            .unwrap();
        core.try_enqueue_file_done(file(2, 1))
            .unwrap();

        let mut cutoff = core.file_done_turn_cutoff(1);
        assert_eq!(core.pop_file_done(&mut cutoff), Some(file(1, 1)));
        core.try_enqueue_file_done(file(1, 2))
            .unwrap();
        assert_eq!(core.pop_file_done(&mut cutoff), None);

        let mut next_cutoff = core.file_done_turn_cutoff(64);
        assert_eq!(core.pop_file_done(&mut next_cutoff), Some(file(2, 1)));
        assert_eq!(core.pop_file_done(&mut next_cutoff), Some(file(1, 2)));
        assert_eq!(core.pop_file_done(&mut next_cutoff), None);
    }

    #[test]
    fn stale_pending_key_consumes_the_snapshotted_budget() {
        let core = CoreState::new();
        let stale = file(1, 1);
        let replacement = file(1, 2);
        core.try_enqueue_file_done(stale)
            .unwrap();

        let mut cutoff = core.file_done_turn_cutoff(1);
        assert_eq!(core.pop_file_done(&mut cutoff), Some(stale));
        core.try_enqueue_file_done(replacement)
            .unwrap();
        assert_eq!(core.pop_file_done(&mut cutoff), None);
        assert!(core.has_file_done());
    }

    #[test]
    fn cross_queue_reentry_waits_when_both_cutoffs_were_frozen_at_turn_start() {
        let core = CoreState::new();
        core.try_enqueue_format_start(format_job(1))
            .unwrap();

        let mut format_remaining = core.format_start_turn_cutoff(64);
        let mut file_remaining = core.file_done_turn_cutoff(64);
        assert!(
            core.pop_format_start(&mut format_remaining)
                .is_some()
        );
        core.try_enqueue_file_done(file(1, 1))
            .unwrap();

        assert_eq!(core.pop_file_done(&mut file_remaining), None);
        let mut next_file_remaining = core.file_done_turn_cutoff(64);
        assert_eq!(core.pop_file_done(&mut next_file_remaining), Some(file(1, 1)));
    }

    #[test]
    fn role_local_allocators_are_independent_and_preserve_identity() {
        let first = CoreState::new();
        let second = CoreState::new();
        assert_eq!(first.allocate_file_stream(), Ok(3));
        assert_eq!(first.allocate_file_stream(), Ok(4));
        assert_eq!(second.allocate_file_stream(), Ok(3));
        assert_eq!(first.try_enqueue_format_start(format_job(1)), Ok(StartRequestId::new(1).unwrap()));
        assert_eq!(first.try_enqueue_format_start(format_job(2)), Ok(StartRequestId::new(2).unwrap()));
        assert_eq!(second.try_enqueue_format_start(format_job(1)), Ok(StartRequestId::new(1).unwrap()));

        let mut first_cutoff = first.format_start_turn_cutoff(64);
        assert_eq!(
            first.pop_format_start(&mut first_cutoff),
            Some(FormatStartRequest {
                id: StartRequestId::new(1).unwrap(),
                job: format_job(1),
            })
        );
        assert_eq!(
            first.pop_format_start(&mut first_cutoff),
            Some(FormatStartRequest {
                id: StartRequestId::new(2).unwrap(),
                job: format_job(2),
            })
        );
        let mut second_cutoff = second.format_start_turn_cutoff(64);
        assert_eq!(
            second.pop_format_start(&mut second_cutoff),
            Some(FormatStartRequest {
                id: StartRequestId::new(1).unwrap(),
                job: format_job(1),
            })
        );
    }

    #[test]
    fn stream_allocation_uses_the_last_positive_c_int_then_exhausts() {
        let core = CoreState::new();
        core.next_file_stream
            .set(Some(i32::MAX));

        assert_eq!(core.allocate_file_stream(), Ok(i32::MAX));
        assert_eq!(core.allocate_file_stream(), Err(FileStreamAllocationError::Exhausted));
    }

    #[test]
    fn failed_enqueue_commits_neither_work_nor_request_identity() {
        let mut core = CoreState::new();
        core.file_done
            .get_mut()
            .fail_next_push_for_test();
        assert_eq!(core.try_enqueue_file_done(file(1, 1)), Err(PendingEnqueueError::StorageUnavailable));
        assert!(!core.has_file_done());

        core.format_start
            .get_mut()
            .fail_next_push_for_test();
        assert_eq!(core.try_enqueue_format_start(format_job(1)), Err(PendingEnqueueError::StorageUnavailable));
        assert!(!core.has_format_start());
        assert_eq!(core.try_enqueue_format_start(format_job(1)), Ok(StartRequestId::new(1).unwrap()));
    }

    struct WakeFlag(AtomicBool);

    impl Wake for WakeFlag {
        fn wake(self: Arc<Self>) {
            self.0
                .store(true, Ordering::SeqCst);
        }
    }

    #[test]
    fn successful_pending_enqueue_wakes_a_registered_driver_wait() {
        let core = CoreState::new();
        let flag = Arc::new(WakeFlag(AtomicBool::new(false)));
        let waker = Waker::from(flag.clone());
        let mut context = Context::from_waker(&waker);
        assert_eq!(core.poll_pending_work(&mut context), Poll::Pending);

        core.try_enqueue_file_done(file(1, 1))
            .unwrap();
        assert!(
            flag.0
                .load(Ordering::SeqCst)
        );
        assert_eq!(core.poll_pending_work(&mut context), Poll::Ready(()));
    }
}
