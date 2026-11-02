use std::cell::{Ref, RefCell, RefMut};
use std::fs::File;
use std::num::NonZeroU64;
use std::rc::Rc;
use std::time::Instant;

use bstr::BString;
use soma_config::config_globals::ConfigGlobals;
use soma_emulator::option_choices::ExtendedKeys;
use soma_emulator::screen_resources::ScreenResources;
use soma_error::error::Result;
use soma_grid::hyperlinks::HyperlinkStore;
use soma_id::model_key::ClientKey;
use soma_id::root_id::RootId;
use soma_log::text_diagnostics::LoggedCharacterTable;
use soma_runtime::flow::transport_progress::TransportProgress;
use soma_runtime::flow::write_protocol::ResourceEpoch;
use soma_runtime::io_resources::io_resources::{IoResources, UnregisteredResource};
use soma_runtime::io_resources::lifecycle::QuiesceIntent;
use soma_slots::slot_map::SlotMap;
use soma_text::width::width_table::WidthTable;
use soma_timer::deadlines::DispatchOrders;
use soma_timer::timer_table::Timers;

use crate::client_terminal::ClientTerminal;
use crate::client_tty::tty::Tty;
use crate::keys::tty_keys::TtyKeys;
use crate::term::{TermCaps, TermDiscoveryInput, tty_term_create};
use crate::tty_state::TtyState;
use crate::tty_timer::{TtyTimerOwner, TtyTimers};

/// The client name the fixture reports to terminal discovery.
const CLIENT_NAME: &[u8] = b"tty-fixture";

/// Terminal-local state assembled from production constructors, without another crate's fixtures.
pub(crate) struct TtyFixture {
    globals: ConfigGlobals,
    orders: DispatchOrders,
    // The fixed turn time every terminal timer is armed from.
    now: Instant,
    screen: ScreenResources,
    resources: RefCell<IoResources>,
    _clients: SlotMap<ClientKey, ()>,
    state: TtyState,
    terminal: RefCell<Box<ClientTerminal>>,
    root: RootId,
    client: ClientKey,
}

impl TtyFixture {
    /// Fresh stores without option defaults, as an empty role root starts, and a TTY registered on one resource
    /// epoch so its deadlines have an owner.
    pub(crate) fn new() -> Self {
        let root = RootId::from_raw(NonZeroU64::MIN);
        let mut clients = SlotMap::default();
        let client = clients.insert(());
        let mut terminal = Box::new(ClientTerminal::new());
        let tty = terminal.tty_mut();
        tty.set_client_identity(root, client);
        let mut resources = IoResources::default();
        let descriptor = File::open("/dev/null").expect("open terminal fixture resource");
        let resource = resources
            .try_register(UnregisteredResource::fd(descriptor.into()))
            .unwrap();
        let source = resources
            .source(resource)
            .unwrap();
        tty.native_mut()
            .register(source, Rc::new(TransportProgress::default()));
        Self {
            globals: ConfigGlobals::new(),
            orders: DispatchOrders::default(),
            now: Instant::now(),
            screen: {
                let widths = Rc::new(WidthTable::default());
                ScreenResources {
                    hyperlink_store: Rc::new(RefCell::new(HyperlinkStore::new(Rc::clone(&widths)))),
                    widths,
                    characters: Rc::new(LoggedCharacterTable::default()),
                    extended_keys: ExtendedKeys::Off,
                }
            },
            resources: RefCell::new(resources),
            _clients: clients,
            state: TtyState::new(),
            terminal: RefCell::new(terminal),
            root,
            client,
        }
    }

    /// Gives another TTY this fixture's client identity, as registering a client does for its terminal.
    pub(crate) fn identify(&self, tty: &mut Tty) -> ClientKey {
        tty.set_client_identity(self.root, self.client);
        self.client
    }

    /// Terminal options remain local to this fixture.
    pub(crate) fn globals(&self) -> &ConfigGlobals {
        &self.globals
    }

    /// Terminal timers shared by the fixture's decoder and terminal.
    pub(crate) fn deadlines(&self) -> TtyTimers<'_> {
        Timers::new(
            self.state
                .timers(),
            &self.orders,
            self.now,
        )
    }

    /// Shared width policy used by terminal decoding and screen grids.
    pub(crate) fn widths(&self) -> &Rc<WidthTable> {
        &self
            .screen
            .widths
    }

    /// Shared character identity table used by terminal decoding and screen grids.
    pub(crate) fn characters(&self) -> &Rc<LoggedCharacterTable> {
        &self
            .screen
            .characters
    }

    /// Shares the fixture's real screen resources when a drawing scene needs a standalone screen.
    pub(crate) fn screen_resources(&self) -> ScreenResources {
        self.screen
            .clone()
    }

    /// Advances the real resource through suspend and resume before terminal takeover.
    pub(crate) fn resume(&self) -> ResourceEpoch {
        let resource = self
            .tty()
            .native()
            .resource()
            .unwrap();
        let mut resources = self
            .resources
            .borrow_mut();
        resources
            .begin_quiesce(resource, QuiesceIntent::Suspend)
            .unwrap();
        resources
            .finish_quiesce(resource)
            .unwrap();
        resources
            .resume(resource)
            .unwrap()
    }

    /// The role's terminal state: registered terminal descriptions, the tty log and the shared tparm variables.
    pub(crate) fn state(&self) -> &TtyState {
        &self.state
    }

    /// Exclusively lends the client terminal for the callback; existing terminal or TTY guards must be dropped.
    fn with_terminal<R>(&self, use_terminal: impl FnOnce(&mut ClientTerminal) -> R) -> R {
        use_terminal(
            &mut self
                .terminal
                .borrow_mut(),
        )
    }

    /// Exclusively lends the fixture's TTY for the callback without exposing its containing terminal.
    pub(crate) fn with_tty<R>(&self, use_tty: impl FnOnce(&mut Tty) -> R) -> R {
        self.with_terminal(|terminal| use_tty(terminal.tty_mut()))
    }

    /// Reads the fixture's TTY; the guard must end before `with_tty`/`tty_mut` or any step that writes it.
    pub(crate) fn tty(&self) -> Ref<'_, Tty> {
        Ref::map(
            self.terminal
                .borrow(),
            |terminal| terminal.tty(),
        )
    }

    /// Writes the fixture's TTY; the guard must end before any other access to it.
    pub(crate) fn tty_mut(&self) -> RefMut<'_, Tty> {
        RefMut::map(
            self.terminal
                .borrow_mut(),
            |terminal| terminal.tty_mut(),
        )
    }

    /// The decoder inputs the server's terminal input assembles: deadlines, width and character tables.
    pub(crate) fn keys(&self) -> TtyKeys<'_> {
        TtyKeys::new(self.deadlines(), self.widths(), self.characters())
    }

    /// Returns the deadline identity of the fixture TTY's currently registered resource epoch.
    pub(crate) fn owner(&self) -> TtyTimerOwner {
        self.with_tty(|tty| {
            tty.native()
                .deadline_owner()
                .expect("fixture TTY has a resource epoch")
        })
    }

    /// Discovers capabilities with the same options and identity as the fixture terminal.
    pub(crate) fn create_term(&self, name: &[u8], capabilities: &[BString]) -> Result<Box<TermCaps>> {
        self.with_terminal(|terminal| {
            let options = self
                .globals
                .global_options()
                .borrow();
            let input = TermDiscoveryInput {
                client_name: CLIENT_NAME,
                name,
                capabilities,
                colorterm: None,
                configured_features: options.array_values(b"terminal-features"),
                overrides: options.array_values(b"terminal-overrides"),
            };
            tty_term_create(&self.state, terminal, input).term
        })
    }
}

impl Default for TtyFixture {
    fn default() -> Self {
        Self::new()
    }
}
