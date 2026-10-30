use crate::client::ClientBorrow;
use crate::command::CommandBorrow;
use crate::command::configuration::start_cfg;
use crate::command::queue::cmdq_next;
use crate::command::target::FindState;
use crate::config::options::OptionDef;
use crate::config::test_support::install_non_command_defaults;
use crate::kernel::geometry::Size;
use crate::kernel::model_key::{SessionKey, WinLinkKey, WindowKey};
use crate::kernel::queue_item::QueueItemId;
use crate::language::{
    ArgString, ArgValue, ArgumentParseSpec, CmdEntryFlags, CmdList, CommandId, CommandSpec, CommandTargetSpec,
};
use crate::queue::QueueState;
use crate::queue::{QueueItemBatch, cmdq_get_command};
use crate::server::{ServerBorrow, ServerIo};
use std::rc::Rc;

pub use super::parser::command_parse_input::test_hooks::{ParserAst, ParserBuildInput, ParserInput, ParserNode};
use crate::language::test_support::command_from_spec;
pub use crate::language::test_support::parse_command;

/// Private command steps that tests above command drive directly (the `test_hooks` beside each item), by source module.
pub mod copy_ctx {
    pub use crate::command::interaction::mode::copy::test_hooks::queue_copy_job;
}

/// See [`copy_ctx`]; `insert` and `contains` are the run-shell store steps the release witness reads through.
pub mod run_shell {
    use crate::command::CommandBorrow;
    pub use crate::command::flow::run_shell::test_hooks::{RunShellInit, cmd_run_shell_start};
    use crate::kernel::model_key::RunShellKey;

    /// Stores a request built from `init`, as `RunShellStore::with_registry_mut` + `RunShellState::new` do.
    pub fn insert(command: CommandBorrow<'_>, init: RunShellInit) -> RunShellKey {
        crate::command::flow::run_shell::test_hooks::insert(command, init)
    }

    /// Whether the store still holds `key`.
    pub fn contains(command: CommandBorrow<'_>, key: RunShellKey) -> bool {
        command
            .run_shells()
            .with_registry_mut(|shells| {
                shells
                    .get_mut(key)
                    .is_some()
            })
    }
}

/// Lower-context items the connection tests name; connection's own dependencies stop above these contexts.
pub mod lower_contexts {
    pub use crate::config::options::{OptionDef, OptionOwner};
    pub use crate::config::test_support::{install_non_command_defaults, wait_item};
    pub use crate::mux::session::Sessions;
    pub use crate::queue::cmdq_get_command;
    pub use crate::ui::test_support::register_client;
}

/// See [`copy_ctx`].
pub mod parser {
    use crate::command::CommandBorrow;
    use crate::command::parser::CommandParseInput;
    use crate::kernel::error::Result;
    use crate::language::CmdList;
    use std::rc::Rc;

    /// `command::parser::parse`.
    pub fn parse(
        command: CommandBorrow<'_>,
        bytes: &[u8],
        input: Option<&mut CommandParseInput>,
    ) -> Result<Rc<CmdList>> {
        crate::command::parser::parse(command, bytes, input)
    }
}

/// See [`copy_ctx`].
pub mod format_jobs {
    use crate::command::CommandBorrow;
    use crate::kernel::model_key::FormatJobKey;

    /// `command::format_jobs::apply_update`.
    pub fn apply_update(command: CommandBorrow<'_>, key: FormatJobKey, lines: Vec<Vec<u8>>) {
        crate::command::format_jobs::apply_update(command, key, lines);
    }

    /// `command::format_jobs::apply_complete`.
    pub fn apply_complete(command: CommandBorrow<'_>, key: FormatJobKey, output: Vec<u8>) {
        crate::command::format_jobs::apply_complete(command, key, output);
    }
}

/// See [`copy_ctx`].
pub mod pane_input_request {
    use crate::command::CommandBorrow;
    use crate::kernel::error::Result;
    use crate::kernel::model_key::PaneKey;
    use crate::kernel::queue_item::QueueItemId;

    /// `PaneInputRequest::start`.
    pub fn start(command: CommandBorrow<'_>, pane: PaneKey, item: QueueItemId) -> Result<bool> {
        crate::command::pane::PaneInputRequest::start(command, pane, item)
    }
}

/// See [`copy_ctx`].
pub mod mode_entry {
    use crate::command::CommandBorrow;
    use crate::kernel::model_key::PaneKey;
    use crate::kernel::queue_item::QueueItemId;
    use crate::kernel::target::ResolvedTarget;
    use crate::language::Args;
    use crate::ui::mode::descriptor::WindowModeDescriptor;

    /// `ModeEntry::new(command).set_pane(..)`.
    pub fn set_pane(
        command: CommandBorrow<'_>,
        pane_key: PaneKey,
        source_pane: Option<PaneKey>,
        descriptor: &'static WindowModeDescriptor,
        item: Option<QueueItemId>,
        target: Option<&ResolvedTarget>,
        args: Option<&mut Args>,
    ) -> bool {
        crate::command::interaction::mode::entry::ModeEntry::new(command).set_pane(
            pane_key,
            source_pane,
            descriptor,
            item,
            target,
            args,
        )
    }
}

/// See [`copy_ctx`]: a synchronous observer inside the real file delivery stack.
pub mod file_operations {
    pub use crate::command::file_operations::probe::{FileProbe, register};
}

/// See [`copy_ctx`].
pub mod owned_pipe_pane_request {
    pub use crate::command::pane::pipe::owned_pipe_pane_request::test_hooks::{
        cancel_pipe_pane_request, commit_pipe_pane_request, complete_pipe_pane_request, fail_pipe_pane_close,
        run_pipe_pane_request,
    };
}

/// Forwarders the parser bench's frozen table parser calls; each calls only the crate-private item it is named after.
/// Only the bench enables the feature without `cfg(test)`, and only it calls them.
#[cfg(feature = "test-support")]
pub mod queues {
    use crate::command::CommandBorrow;
    use crate::kernel::error::bytes::ByteWriter;
    use crate::kernel::queue_item::QueueItemId;

    /// `CommandQueues::item(id).print_fmt(build)`.
    pub fn print_item(command: CommandBorrow<'_>, item: QueueItemId, build: impl FnOnce(&mut ByteWriter)) {
        crate::command::queue::queues::CommandQueues::new(command)
            .item(item)
            .print_fmt(build);
    }
}

/// Forwarders to `FindState`'s crate-private steps, for the parser bench's frozen table parser.
#[cfg(feature = "test-support")]
pub mod find_state {
    use crate::client::ClientRegistry;
    use crate::command::CommandBorrow;
    use crate::command::target::FindState;
    use crate::kernel::model_key::ClientKey;
    use crate::kernel::target::FindFlags;
    use crate::mux::ModelRegistry;
    use crate::process::PaneProcessRegistry;

    /// `FindState::is_valid`.
    pub fn is_valid(state: &FindState, command: CommandBorrow<'_>) -> bool {
        state.is_valid(command)
    }

    /// `FindState::import_target`.
    pub fn import_target(state: &mut FindState, target: crate::kernel::target::ResolvedTarget) {
        state.import_target(target);
    }

    /// `FindState::snapshot`: the session, winlink and pane keys its accessors return.
    pub fn snapshot(state: &FindState) -> crate::kernel::target::ResolvedTarget {
        state.snapshot()
    }

    /// `FindState::fill_from_client`.
    pub fn fill_from_client(
        state: &mut FindState,
        models: &ModelRegistry,
        processes: &PaneProcessRegistry,
        clients: &ClientRegistry,
        client: Option<ClientKey>,
        flags: FindFlags,
    ) -> bool {
        state.fill_from_client(models, processes, clients, client, flags)
    }
}

/// The server fixture's stores plus the six the command bundle adds, assembled only through `CommandBorrow::new`
/// as the role root assembles it. The I/O half is the server layer's `ServerIoFixture`.
// Declaration order is drop order: in the role root the run-shell and file-operation owners drop before the client
// files and the four queue-side owners after queue storage, so they bracket the server stores here.
pub struct CommandFixture {
    run_shells: crate::command::flow::run_shell::run_shell_store::RunShellStore,
    file_operations: crate::command::file_operations::FileOperations,
    server: crate::server::test_support::ServerFixture,
    command_state: crate::command::queue::CommandState,
    source_files: crate::command::flow::source_file::SourceFiles,
    copy_jobs: crate::command::interaction::copy_jobs::CopyJobs,
    tree_continuations: crate::ui::mode::list::tree_continuations::TreeContinuations,
}

impl CommandFixture {
    /// Fresh stores without option defaults, as an empty role root starts them.
    pub fn new() -> Self {
        Self {
            run_shells: crate::command::flow::run_shell::run_shell_store::RunShellStore::new(),
            file_operations: Default::default(),
            server: crate::server::test_support::ServerFixture::new(),
            command_state: crate::command::queue::CommandState::new(),
            source_files: Default::default(),
            copy_jobs: Default::default(),
            tree_continuations: Default::default(),
        }
    }

    /// The command bundle over this fixture's stores, assembled as the role root assembles it.
    pub fn borrow(&self) -> crate::command::CommandBorrow<'_> {
        crate::command::CommandBorrow::new(
            self.server
                .borrow(),
            &self.run_shells,
            &self.file_operations,
            &self.command_state,
            &self.source_files,
            &self.copy_jobs,
            &self.tree_continuations,
        )
    }

    /// The server fixture below, for its scene steps.
    pub fn server(&self) -> &crate::server::test_support::ServerFixture {
        &self.server
    }
}

/// The root's test-facing surface over the fixture: command tests were written against the role root, and each
/// accessor here assembles exactly the bundle (or calls exactly the lower store step) the root method does.
impl CommandFixture {
    /// Shares the fixture as the root's `shared_state` shares the root.
    pub fn shared_state(self: &Rc<Self>) -> Rc<Self> {
        Rc::clone(self)
    }

    pub fn command_borrow(&self) -> crate::command::CommandBorrow<'_> {
        self.borrow()
    }

    pub fn server_borrow(&self) -> crate::server::ServerBorrow<'_> {
        self.server
            .borrow()
    }

    pub fn ui_borrow(&self) -> crate::ui::UiBorrow<'_> {
        self.server_borrow()
            .ui()
    }

    pub fn mux_borrow(&self) -> crate::mux::MuxBorrow<'_> {
        self.server_borrow()
            .mux()
    }

    pub fn client_borrow(&self) -> crate::client::ClientBorrow<'_> {
        self.server_borrow()
            .clients()
    }

    pub fn events_borrow(&self) -> crate::events::EventsBorrow<'_> {
        self.server_borrow()
            .events()
    }

    pub fn format_borrow(&self) -> crate::format::FormatBorrow<'_> {
        self.server_borrow()
            .formats()
    }

    pub fn control_borrow(&self) -> crate::control::ControlBorrow<'_> {
        self.server_borrow()
            .control()
    }

    pub fn monitor_borrow(&self) -> crate::events::monitor::MonitorBorrow<'_> {
        self.events_borrow()
            .monitors()
    }

    pub fn options(&self, owner: crate::config::options::OptionOwner) -> crate::mux::options::OptionView<'_> {
        self.format_borrow()
            .options(owner)
    }

    pub fn handle(&self) -> crate::kernel::RootId {
        self.client_borrow()
            .root()
    }

    pub fn set_socket_path(&self, socket_path: bstr::BString) {
        *self
            .server_borrow()
            .socket_path()
            .borrow_mut() = socket_path;
    }

    pub fn turn_clock(&self) -> &crate::runtime::TurnClock {
        self.events_borrow()
            .turn_clock()
    }

    pub fn deadline_revision_cutoff(&self) -> crate::runtime::DeadlineRevision {
        self.mux_borrow()
            .deadlines()
            .records()
            .borrow()
            .revision_cutoff()
    }

    pub fn pop_due(
        &self,
        now: tokio::time::Instant,
        cutoff: crate::runtime::DeadlineRevision,
    ) -> Option<crate::deadline::DueDeadline> {
        self.mux_borrow()
            .deadlines()
            .records()
            .borrow_mut()
            .pop_due(now, cutoff)
    }

    pub fn deferred_free_turn_cutoff(&self, budget: usize) -> usize {
        self.mux_borrow()
            .deferred_frees()
            .turn_cutoff(budget)
    }

    pub fn pop_deferred_free(&self, remaining: &mut usize) -> Option<crate::kernel::DeferredFree> {
        self.mux_borrow()
            .deferred_frees()
            .pop(remaining)
    }

    pub fn begin_shutdown(&self) {
        self.mux_borrow()
            .pending_work()
            .begin_shutdown();
    }
}

/// A command-layer role owner, as `CoreOwner` is the root's.
pub type CommandOwner = Rc<CommandFixture>;

/// A fresh command-layer owner, as `test_core()` gives a fresh role root.
pub fn test_core() -> CommandOwner {
    Rc::new(CommandFixture::new())
}

/// The root's shared form of a fresh owner; the fixture has one form.
pub fn shared_core() -> CommandOwner {
    test_core()
}

/// Runs one short exclusive monitor-registry inspection, as the root's test helper of the same name does.
pub fn with_monitors_mut<R>(
    core: &CommandFixture,
    f: impl FnOnce(
        &mut crate::kernel::slots::SlotMap<
            crate::kernel::model_key::MonitorKey,
            crate::events::monitor::MonitorSet,
        >,
    ) -> R,
) -> R {
    let state = core
        .monitor_borrow()
        .monitors();
    let mut monitors = crate::events::test_support::event_monitor_state::registry(state).borrow_mut();
    f(&mut monitors)
}

/// A local runtime for a test body, as the root's `run_role` gives one to a role.
pub use crate::runtime::test_support::run_local as run_role;

/// Stands in for the role driver of a command test: it holds the owner as the driver holds the root (so the owner
/// drops when this does), and lends the server layer's I/O half. Command tests only borrow I/O views; the driver's
/// turns are the app's, and tests that need them live there.
pub struct IoFixture {
    io: crate::server::test_support::ServerIoFixture,
    owner: CommandOwner,
}

impl IoFixture {
    /// Takes the owner, as `RoleDriver::start` takes the root. No task is spawned.
    pub fn start(owner: CommandOwner) -> std::io::Result<Self> {
        Ok(Self {
            io: crate::server::test_support::ServerIoFixture::new(),
            owner,
        })
    }

    pub fn io_context(&mut self) -> ServerIo<'_> {
        self.io
            .io_context()
    }

    /// The server layer's I/O half itself, for the protocol endpoint's tests that also need the peer table (command
    /// is not an endpoint, so it does not name the transport).
    pub fn server_io(&mut self) -> &mut crate::server::test_support::ServerIoFixture {
        &mut self.io
    }

    /// Adopts a connected client socket the way the server adopts its starting client.
    pub fn connect(&mut self, fd: std::os::fd::OwnedFd) -> crate::kernel::model_key::ClientKey {
        self.io
            .connect(
                self.owner
                    .server(),
                fd,
            )
    }

    /// Freezes this turn's format-start count from the format store, as the driver's turn cutoff does.
    pub fn format_start_turn_cutoff(&self) -> usize {
        // The driver's per-turn budget for pending work (`app::driver::PENDING_WORK_DISPATCH_QUANTUM`).
        const PENDING_WORK_DISPATCH_QUANTUM: usize = 64;
        self.owner
            .format_borrow()
            .starts()
            .turn_cutoff(PENDING_WORK_DISPATCH_QUANTUM)
    }

    /// Takes the next format start within a frozen count, as the driver's `pop_format_start` does.
    pub fn pop_format_start(&mut self, remaining: &mut usize) -> Option<crate::format::FormatStartRequest> {
        self.owner
            .format_borrow()
            .starts()
            .pop_before_cutoff(remaining)
    }

    /// Whether any format start waits for a turn, as the driver's `has_pending_format_start` reads it.
    pub fn has_pending_format_start(&self) -> bool {
        self.owner
            .format_borrow()
            .starts()
            .has_pending()
    }

    /// The driver's shutdown: the stand-in spawned no task, so there is nothing to close or join; the I/O half and
    /// the owner are released when the stand-in drops, as the driver releases its root.
    pub async fn shutdown(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The root helpers command tests used, over the command fixture; each forwards to the same lower step the root's
/// version forwards to.
pub mod root {
    use super::{CommandFixture, CommandOwner, IoFixture};
    use crate::kernel::geometry::Size;
    use crate::kernel::model_key::{ClientKey, PaneKey, WindowKey};
    use crate::server::test_support as S;
    use crate::ui::test_support as U;

    pub use crate::ui::test_support::{inert_prompt_continuation, prompt_release_witness};

    /// The fixture's client adoption; `core` must be the owner `driver` was started with.
    pub fn connect_client(
        _core: &CommandFixture,
        driver: &mut IoFixture,
        fd: std::os::fd::OwnedFd,
    ) -> ClientKey {
        driver.connect(fd)
    }

    /// The identify step `MSG_IDENTIFY_CWD` for `path` runs: the frame only decodes the NUL-terminated path and calls it.
    pub fn identify_cwd(core: &CommandFixture, _driver: &mut IoFixture, key: ClientKey, path: &[u8]) {
        crate::client::ClientIdentify::new(core.client_borrow(), key).cwd(path);
    }

    /// The identify step `MSG_IDENTIFY_ENVIRON` runs for a NUL-terminated `entry`: the frame decodes the entry
    /// without its terminating NUL and calls it.
    pub fn identify_environment(core: &CommandFixture, _driver: &mut IoFixture, key: ClientKey, entry: &[u8]) {
        let entry = entry
            .strip_suffix(b"\0")
            .expect("the frame carries a NUL-terminated entry");
        crate::client::ClientIdentify::new(core.client_borrow(), key).environ(entry);
    }

    pub fn refresh_settings(core: &CommandFixture) {
        S::refresh_settings(core.server_borrow());
    }

    pub fn registered_parser_count(core: &CommandFixture) -> usize {
        S::registered_parser_count(core.server_borrow())
    }

    pub fn pane(core: &CommandFixture, size: Size) -> PaneKey {
        U::pane(core.ui_borrow(), size)
    }

    pub fn split_window(core: &CommandFixture, sx: u32, sy: u32) -> (WindowKey, PaneKey, PaneKey) {
        S::split_window(core.server_borrow(), sx, sy)
    }

    /// An owner with the `extended-keys` default screen initialization reads, and a `width`×`height` copy state.
    pub fn copy_state(
        width: u32,
        height: u32,
    ) -> (CommandOwner, crate::ui::mode::copy::copy_mode_state::CopyModeState) {
        let core = super::test_core();
        let definition = crate::config::options::OptionDef::find(b"extended-keys").expect("known option");
        core.mux_borrow()
            .globals()
            .global_options()
            .borrow_mut()
            .set_default(definition, None);
        let state = crate::ui::mode::copy::test_support::sized_state(core.ui_borrow(), width, height);
        (core, state)
    }

    /// The root `PaneFixture` over a command owner: the server layer's pane scene with the root's screen options.
    pub struct PaneFixture {
        core: CommandOwner,
        pane: PaneKey,
        clients: Vec<ClientKey>,
        transcripts: std::cell::RefCell<Vec<Vec<u8>>>,
    }

    impl PaneFixture {
        pub fn new(client_count: usize) -> Self {
            let core = super::test_core();
            let global_options = core
                .mux_borrow()
                .globals()
                .global_options();
            for name in [b"message-limit".as_slice(), b"extended-keys"] {
                let definition = crate::config::options::OptionDef::find(name).expect("known option");
                global_options
                    .borrow_mut()
                    .set_default(definition, None);
            }
            global_options
                .borrow_mut()
                .set_number(b"message-limit", 1000);
            let (pane, clients) = S::build_pane_scene(core.server_borrow(), client_count);
            Self {
                core,
                pane,
                clients,
                transcripts: std::cell::RefCell::new(vec![Vec::new(); client_count]),
            }
        }

        pub fn core(&self) -> &CommandOwner {
            &self.core
        }

        pub fn pane(&self) -> PaneKey {
            self.pane
        }

        pub fn parse(&self, bytes: &[u8]) {
            crate::server::pane_input::parse_buffer(
                self.core
                    .server_borrow(),
                self.pane,
                bytes,
            );
        }

        pub fn replies(&self) -> Vec<u8> {
            let owner = self
                .core
                .mux_borrow()
                .with_registry_and_screens(|_, screens| {
                    screens
                        .get(self.pane)
                        .unwrap()
                        .input_parser_owner()
                        .unwrap()
                });
            let emulator = self
                .core
                .ui_borrow()
                .emulator();
            emulator
                .with_input_parser(owner, crate::emulator::test_support::input::ReplyCapture::take_replies)
                .unwrap()
        }

        pub fn tty_bytes(&self, index: usize) -> Vec<u8> {
            let written = S::client_tty::tty_bytes(
                self.core
                    .client_borrow(),
                self.clients[index],
            );
            let mut transcripts = self
                .transcripts
                .borrow_mut();
            transcripts[index].extend_from_slice(&written);
            transcripts[index].clone()
        }
    }

    impl Drop for PaneFixture {
        fn drop(&mut self) {
            S::release_pane_scene(
                self.core
                    .server_borrow(),
                self.pane,
                &self.clients,
            );
        }
    }

    pub mod client_tty {
        use super::CommandFixture;
        use crate::kernel::model_key::ClientKey;

        pub fn tty_bytes(core: &CommandFixture, key: ClientKey) -> Vec<u8> {
            crate::server::test_support::client_tty::tty_bytes(core.client_borrow(), key)
        }
    }

    pub mod formats {
        use super::CommandFixture;
        use crate::format::FormatTree;

        pub fn tree(core: &CommandFixture) -> Box<FormatTree<'_>> {
            crate::server::test_support::format_tree(core.server_borrow())
        }
    }

    pub mod control {
        use super::CommandFixture;
        use crate::kernel::model_key::ClientKey;

        pub fn queued_client(core: &CommandFixture) -> ClientKey {
            crate::server::test_support::control::queued_client(core.server_borrow())
        }

        pub fn replies(core: &CommandFixture, client: ClientKey) -> Vec<Vec<u8>> {
            crate::server::test_support::control::replies(core.server_borrow(), client)
        }
    }

    pub mod clients {
        use super::CommandFixture;
        use crate::kernel::client_flags::ClientFlags;
        use crate::kernel::model_key::{ClientKey, SessionKey};

        pub use crate::ui::test_support::register_client;

        pub fn register_test_client(core: &CommandFixture, name: &[u8]) -> ClientKey {
            register_client(core.ui_borrow(), name, ClientFlags::empty(), None)
        }

        pub fn register_test_client_with_flags(
            core: &CommandFixture,
            name: &[u8],
            flags: ClientFlags,
        ) -> ClientKey {
            register_client(core.ui_borrow(), name, flags, None)
        }

        pub fn register_test_client_with_session(
            core: &CommandFixture,
            name: &[u8],
            session: SessionKey,
        ) -> ClientKey {
            register_client(core.ui_borrow(), name, ClientFlags::empty(), Some(session))
        }

        pub fn register_test_client_with_flags_and_session(
            core: &CommandFixture,
            name: &[u8],
            flags: ClientFlags,
            session: Option<SessionKey>,
        ) -> ClientKey {
            register_client(core.ui_borrow(), name, flags, session)
        }

        pub fn install_status_deadline_orders(core: &CommandFixture, key: ClientKey) {
            crate::ui::test_support::install_status_deadline_orders(core.ui_borrow(), key);
        }

        pub fn session(core: &CommandFixture, name: &[u8]) -> SessionKey {
            crate::server::test_support::session(core.server_borrow(), name)
        }
    }
}

/// Snapshots causes through the public data steps, restoring their order before any effects run.
pub fn config_causes(clients: ClientBorrow<'_>) -> Vec<Vec<u8>> {
    let state = clients.config();
    let causes = state.take_causes();
    let bytes: Vec<_> = causes
        .iter()
        .map(|cause| cause.to_vec())
        .collect();
    for cause in causes {
        state.push_cause(cause.into());
    }
    bytes
}

/// Records raw config diagnostics through their production data boundary.
pub fn record_config_cause(
    clients: ClientBorrow<'_>,
    build: impl FnOnce(&mut crate::kernel::error::bytes::ByteWriter),
) {
    clients
        .config()
        .push_cause(crate::kernel::error::bytes::build_bytes(build));
}

/// Creates an attached session with a current window and active pane for config cause routing.
pub fn config_cause_target(
    server: ServerBorrow<'_>,
    name: &[u8],
) -> (SessionKey, crate::kernel::model_key::PaneKey) {
    let session = server
        .mux()
        .with_registry_mut(|registry| insert_session(registry, name, 1, 0));
    let link = link_window(server, session, 0, name);
    let pane = server
        .mux()
        .with_registry(|registry| {
            let target = registry
                .targets()
                .winlink_target(link);
            target
                .pane
                .unwrap()
        });
    (session, pane)
}

/// A private directory for one config use-case test's files.
pub fn config_scratch_directory(case: &str) -> std::path::PathBuf {
    let directory = soma_test_harness::repo_root()
        .join("_ref/tmp")
        .join(format!("cfg-{case}-{}", std::process::id()));
    std::fs::create_dir_all(&directory).expect("failed to create cfg scratch directory");
    directory
}

/// The synthetic-command handler lookup of every test build: the tables here, plus (in command's own test build) the
/// tables of its unit tests' modules.
pub mod synthetic {
    use super::*;
    use crate::command::queue::CmdCtx;
    use crate::command::table::{CmdExec, CmdResult};
    use crate::kernel::queue_item::QueueFlow;
    use crate::language::Command;

    /// Synthetic specs are outside the production catalogue; their execution bindings stay in test-only tables.
    /// Pointer identity keeps fixture names, flags and argument metadata in their sole spec definitions.
    /// Catalogue specs return `None` and run through the production identity dispatch.
    pub fn synthetic_handler(spec: &'static CommandSpec) -> Option<CmdExec> {
        [HANDLERS]
            .into_iter()
            .chain(
                unit_tables::TABLES
                    .iter()
                    .copied(),
            )
            .flatten()
            .find(|(entry, _)| std::ptr::eq(*entry, spec))
            .map(|&(_, exec)| exec)
    }

    /// A pipe-pane spec whose handler defers its completion and fires `test-pipe-dispatch`.
    pub static DEFERRED_PIPE: CommandSpec = CommandSpec {
        id: CommandId::PipePane,
        name: "pipe-pane",
        description: "",
        alias: None,
        args: ArgumentParseSpec {
            template: "",
            lower: 0,
            upper: 0,
            cb: None,
        },
        usage: "",
        source: CommandTargetSpec::NONE,
        target: CommandTargetSpec::NONE,
        flags: CmdEntryFlags::AFTER_HOOK,
    };

    /// A sibling that prints `sibling`.
    pub static SIBLING: CommandSpec = CommandSpec {
        name: "test-pipe-sibling",
        flags: CmdEntryFlags::empty(),
        ..DEFERRED_PIPE
    };

    /// Starts a pane stdin request on the item's target pane and waits.
    pub static STDIN_WAIT: CommandSpec = CommandSpec {
        name: "test-stdin-wait",
        ..SIBLING
    };

    static TAIL_ENTRY: CommandSpec = CommandSpec {
        name: "test-owner-tail",
        args: ArgumentParseSpec {
            template: "",
            lower: 1,
            upper: u32::MAX,
            cb: None,
        },
        ..WAIT_ENTRY
    };

    /// Passes predecessor identities as values, not captured queue work or retained command lists.
    pub fn tail_observer(
        clients: ClientBorrow<'_>,
        state: Rc<QueueState>,
        label: &[u8],
        predecessors: &[QueueItemId],
    ) -> QueueItemBatch {
        let ids: Vec<_> = predecessors
            .iter()
            .map(|id| format!("{id:?}"))
            .collect();
        let mut words = vec![label];
        words.extend(
            ids.iter()
                .map(|id| id.as_bytes()),
        );
        synthetic_command(clients, &TAIL_ENTRY, &words, Some(state))
    }

    /// Asserts the predecessors are gone and the tail is current, records the pins and label, then fires the label.
    pub fn observe_tail(command: &Command, context: &mut CmdCtx<'_, '_>) -> CmdResult {
        let command_pack = context.command_borrow();
        let commands = command_pack
            .clients()
            .queue();
        let argument_count = command
            .args()
            .count();
        for index in 1..argument_count {
            let predecessor = command
                .args()
                .string(index)
                .unwrap();
            let predecessor: &[u8] = predecessor.as_ref();
            assert!(
                !commands
                    .items()
                    .keys()
                    .any(|id| format!("{id:?}").as_bytes() == predecessor),
                "predecessor must be removed before tail dispatch"
            );
        }
        let (owner, client) = commands.with_item(context.item_id(), |item| {
            (
                item.queue_owner()
                    .unwrap(),
                item.client(),
            )
        });
        commands.with_queue(owner, |queue| {
            assert_eq!(queue.current(), Some(context.item_id()));
            assert_eq!(
                queue
                    .items()
                    .front(),
                Some(&context.item_id())
            );
        });
        let pins = command_pack
            .clients()
            .with_clients(|clients| client.and_then(|client| clients.client_pins(client)));
        if let Some(pins) = pins {
            context
                .state()
                .add_format(b"tail-pins", |value| {
                    value.bytes(
                        pins.to_string()
                            .as_bytes(),
                    )
                });
        }
        let label = command
            .args()
            .string(0)
            .unwrap();
        record_trace(context.state(), std::str::from_utf8(label).unwrap());
        // Synchronous observers see the origin, before the synthetic command's own completion.
        context.insert_hook(None, |name| name.bytes(label));
        Ok(QueueFlow::Normal)
    }

    static HANDLERS: &[(&CommandSpec, CmdExec)] = &[
        (&DEFERRED_PIPE, |_, context| {
            assert!(context.defer_completion());
            context.insert_hook(None, |name| name.bytes(b"test-pipe-dispatch"));
            Ok(QueueFlow::Wait)
        }),
        (&SIBLING, |_, context| {
            context.print_data(b"sibling");
            Ok(QueueFlow::Normal)
        }),
        (&STDIN_WAIT, |_, context| {
            let pane = context
                .state()
                .current_target()
                .pane
                .unwrap();
            assert!(
                crate::command::pane::PaneInputRequest::start(context.command_borrow(), pane, context.item_id())
                    .unwrap()
            );
            Ok(QueueFlow::Wait)
        }),
        (&TAIL_ENTRY, observe_tail),
        (&WAIT_ENTRY, |_, _| Ok(QueueFlow::Wait)),
        (&RECORD_ENTRY, |command, context| {
            let key = command
                .args()
                .string(0)
                .unwrap();
            let runs = recorded_runs(context.state(), key) + 1;
            context
                .state()
                .add_format(key, |value| {
                    value.bytes(
                        runs.to_string()
                            .as_bytes(),
                    )
                });
            Ok(QueueFlow::Normal)
        }),
        (&TRACE_ENTRY, |command, context| {
            let label = command
                .args()
                .string(0)
                .unwrap();
            record_trace(context.state(), std::str::from_utf8(label).unwrap());
            Ok(QueueFlow::Normal)
        }),
    ];

    /// Outside command's own test build there are no unit-test tables.
    #[cfg(not(test))]
    mod unit_tables {
        use crate::command::table::CmdExec;
        use crate::language::CommandSpec;

        pub(super) static TABLES: &[&[(&CommandSpec, CmdExec)]] = &[];
    }

    /// The tables of command's unit-test modules, which exist only in its own test build.
    #[cfg(test)]
    mod unit_tables {
        use crate::command::table::CmdExec;
        use crate::language::CommandSpec;

        pub(super) static TABLES: &[&[(&CommandSpec, CmdExec)]] = &[
            crate::command::configuration::startup::tests::HANDLERS,
            crate::command::prompt::command::tests::HANDLERS,
            crate::command::prompt::confirm::tests::HANDLERS,
            crate::command::buffer::load::tests::HANDLERS,
            crate::command::interaction::key_dispatch::tests::dispatch_witnesses::HANDLERS,
            crate::command::args::prepared_command_state::tests::preparation::HANDLERS,
            crate::command::flow::if_shell::tests::HANDLERS,
            crate::command::configuration::load::tests::HANDLERS,
            crate::command::pane::pipe::owned_pipe_pane_request::tests::replacement_order::HANDLERS,
            crate::command::queue::queue_item_handle::tests::completion_behavior_tests::HANDLERS,
            crate::command::queue::queues::tests::lifecycle_traces::HANDLERS,
            crate::command::session::new::tests::session_grouping::HANDLERS,
            crate::command::queue::queues::tests::queue_witnesses::HANDLERS,
            crate::command::queue::queues::tests::queue_witnesses::TAIL_HANDLERS,
            crate::command::queue::queues::tests::reentrant_hook::HANDLERS,
            crate::command::queue::queues::tests::queue_witnesses::selection_and_origins::HANDLERS,
        ];
    }
}

pub static WAIT_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::AttachSession,
    name: "test-queue-wait",
    description: "",
    alias: None,
    args: ArgumentParseSpec {
        template: "",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: "",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::empty(),
};

static RECORD_ENTRY: CommandSpec = CommandSpec {
    name: "test-queue-record",
    args: ArgumentParseSpec {
        template: "",
        lower: 1,
        upper: 1,
        cb: None,
    },
    ..WAIT_ENTRY
};
static TRACE_ENTRY: CommandSpec = CommandSpec {
    name: "test-queue-trace",
    ..RECORD_ENTRY
};

/// Builds a synthetic command through the same argument and list ownership paths as real commands.
pub fn synthetic_command(
    clients: ClientBorrow<'_>,
    spec: &'static CommandSpec,
    words: &[&[u8]],
    state: Option<Rc<QueueState>>,
) -> QueueItemBatch {
    synthetic_batch(clients, spec, words, state)
}

/// Builds fixture language and queue values from live lower-context inputs, without executing commands.
pub fn synthetic_batch(
    inputs: crate::client::ClientBorrow<'_>,
    spec: &'static CommandSpec,
    words: &[&[u8]],
    state: Option<Rc<QueueState>>,
) -> QueueItemBatch {
    let mut values = vec![ArgValue::from(spec.name)];
    values.extend(
        words
            .iter()
            .map(|word| ArgValue::String(ArgString::from(*word))),
    );
    let args = spec
        .args
        .parse(
            &mut values,
            spec.name
                .as_bytes(),
            spec.usage
                .as_bytes(),
        )
        .unwrap();
    let mut list = CmdList::new(
        inputs
            .queue()
            .list_groups(),
        inputs
            .mux()
            .widths(),
    );
    list.append(command_from_spec(spec, args, None, 0, Default::default()));
    cmdq_get_command(Rc::new(list), state)
}

/// A waiting command with no effects or deferred-completion owner.
pub fn waiting_command(clients: ClientBorrow<'_>) -> QueueItemBatch {
    synthetic_command(clients, &WAIT_ENTRY, &[], None)
}

/// Counts executions under an argument-selected key in the item's shared queue state.
pub fn recording_command(clients: ClientBorrow<'_>, state: Rc<QueueState>, key: &[u8]) -> QueueItemBatch {
    synthetic_command(clients, &RECORD_ENTRY, &[key], Some(state))
}

/// Reads a synthetic recorder's count without retaining a queue-storage borrow.
pub fn recorded_runs(state: &QueueState, key: &[u8]) -> usize {
    let formats = state.formats();
    match formats.get(key) {
        Some(value) => std::str::from_utf8(value)
            .unwrap()
            .parse()
            .unwrap(),
        None => 0,
    }
}

/// Records ordered observations from handlers and synchronous event sinks in one shared state.
pub fn record_trace(state: &QueueState, label: &str) {
    let mut trace = {
        let formats = state.formats();
        formats
            .get(b"queue-test-trace".as_slice())
            .cloned()
            .unwrap_or_default()
    };
    trace.extend_from_slice(label.as_bytes());
    trace.push(b'\n');
    state.add_format(b"queue-test-trace", |value| value.bytes(&trace));
}

/// Returns the trace at the current observation point, without borrowing it across effects.
pub fn queue_trace(state: &QueueState) -> Vec<String> {
    let formats = state.formats();
    let Some(trace) = formats.get(b"queue-test-trace".as_slice()) else {
        return Vec::new();
    };
    let text = std::str::from_utf8(trace).unwrap();
    text.lines()
        .map(str::to_owned)
        .collect()
}

/// A synthetic command whose trace label is an argument, not a captured value.
pub fn tracing_command(clients: ClientBorrow<'_>, state: Rc<QueueState>, label: &str) -> QueueItemBatch {
    synthetic_command(clients, &TRACE_ENTRY, &[label.as_bytes()], Some(state))
}

/// The production empty-list continuation, retaining neither a command list nor caller state.
pub fn empty_command(clients: ClientBorrow<'_>) -> QueueItemBatch {
    let list = CmdList::new(
        clients
            .queue()
            .list_groups(),
        clients
            .mux()
            .widths(),
    );
    cmdq_get_command(Rc::new(list), None)
}

/// Whether no identity is stored, regardless of flags, index or registry liveness.
pub fn has_no_identity(state: &FindState) -> bool {
    let target = state.snapshot();
    target
        .session
        .is_none()
        && target
            .winlink
            .is_none()
        && target
            .window
            .is_none()
        && target
            .pane
            .is_none()
}

/// Runs pending global callbacks before releasing their role root.
pub fn drain_global_queue(owner: CommandOwner) {
    run_role(|| async move {
        let core = owner.shared_state();
        let mut driver = IoFixture::start(owner).unwrap();
        cmdq_next(core.command_borrow(), None, &mut driver.io_context());
        driver
            .shutdown()
            .await
            .unwrap();
    })
    .unwrap();
}

/// A real identity whose callback has completed, for stale-item and value-collection tests.
pub fn completed_item() -> QueueItemId {
    let [item] = completed_items();
    item
}

/// Allocates all collection-test identities with one role driver, then completes their callbacks.
pub fn completed_items<const N: usize>() -> [QueueItemId; N] {
    let core = test_core();
    let items = std::array::from_fn(|_| {
        core.client_borrow()
            .admission()
            .append(None, empty_command(core.client_borrow()))
    });
    drain_global_queue(core);
    items
}

/// A registered window with the inherited defaults needed by production pane construction.
pub fn window(server: ServerBorrow<'_>, size: Size) -> WindowKey {
    crate::server::test_support::window(server, size)
}

/// Registers and name-indexes a byte-named session; the registry-only step is the mux fixture's.
pub use crate::mux::test_support::indexed_session as insert_session;

/// Three indexed panes with the first active and the second remembered as the last pane.
pub fn link_window(server: ServerBorrow<'_>, session: SessionKey, index: i32, name: &[u8]) -> WinLinkKey {
    crate::server::test_support::link_window(server, session, index, name)
}

/// Non-command defaults can be installed directly, without parsing while an option store is borrowed.
pub fn initialize_options(mux: crate::mux::MuxBorrow<'_>) {
    install_non_command_defaults(mux.globals());
}

/// Finishes an empty startup through the same queued completion as the server.
pub fn finish_loading(command: CommandBorrow<'_>, io: &mut ServerIo<'_>) {
    let mux = command.mux();
    let globals = mux.globals();
    globals
        .global_options()
        .borrow_mut()
        .set_default(OptionDef::find(b"history-file").unwrap(), None);
    start_cfg(command);
    cmdq_next(command, None, io);
    if let Some(client) = globals.cfg_client() {
        cmdq_next(command, Some(client), io);
    }
    assert!(
        command
            .clients()
            .config()
            .is_finished(),
        "config completion did not run"
    );
}

/// Prompt input observers: the ui stores a probe's observer type-erased, and `prompt::dispatch` (command) delivers input
/// to it, so the observer's type lives here.
pub mod prompt_probe {
    use crate::command::CommandBorrow;
    use crate::kernel::model_key::ClientKey;
    use crate::ui::prompt::continuation::probe::PromptProbe;
    use crate::ui::prompt::{PromptContinuation, PromptKeyResult, PromptResult};

    /// The input observer `prompt::dispatch` recovers from a probe.
    pub type Observer =
        Box<dyn FnMut(CommandBorrow<'_>, Option<ClientKey>, Option<&[u8]>, PromptKeyResult) -> PromptResult>;

    /// Wraps an input observer in the type `prompt::dispatch` recovers.
    pub fn observer(
        callback: impl FnMut(CommandBorrow<'_>, Option<ClientKey>, Option<&[u8]>, PromptKeyResult) -> PromptResult
        + 'static,
    ) -> Observer {
        Box::new(callback)
    }

    /// A probe continuation whose input runs `callback`, observing no release.
    pub fn input(
        callback: impl FnMut(CommandBorrow<'_>, Option<ClientKey>, Option<&[u8]>, PromptKeyResult) -> PromptResult
        + 'static,
    ) -> PromptContinuation {
        PromptContinuation::Probe(PromptProbe::new(observer(callback), None))
    }
}
