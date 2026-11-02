use std::cell::RefCell;

use bstr::BString;
use soma_client::client_borrow::ClientBorrow;
use soma_control::control_borrow::ControlBorrow;
use soma_control::control_store::ControlStore;
use soma_emulator::input_borrow::InputBorrow;
use soma_emulator::writer_borrow;
use soma_events::events_borrow::EventsBorrow;
use soma_format::format_borrow::FormatBorrow;
use soma_id::model_key::{ClientKey, PaneKey};
use soma_mux::mux_borrow::MuxBorrow;
use soma_queue::wait_state::WaitState;
use soma_timer::timer_table::Timers;
use soma_ui::pane::visible_screen::VisibleScreens;
use soma_ui::ui_borrow::UiBorrow;

use super::buffer::BufferUseCase;
use super::event_dispatch::SinkExecutor;
use super::pane_endpoint::PaneReplies;
use super::pane_presentation::PanePresentation;
use super::server_state::ServerState;
use super::server_timer::ServerTimers;
use super::terminal_input::TerminalInput;

/// Live server inputs and lower-context packs, assembled only by the composition root.
/// Copying this bundle does not borrow cells, sample policy or retain owners.
#[derive(Clone, Copy)]
pub struct ServerBorrow<'a> {
    ui: UiBorrow<'a>,
    controls: &'a ControlStore,
    wait: &'a WaitState,
    state: &'a ServerState,
    sinks: &'a SinkExecutor,
}

impl<'a> ServerBorrow<'a> {
    /// Assembles server inputs without borrowing stores or sampling policy; `sinks` executes event recipients
    /// (`event_dispatch::SINKS` in the server).
    pub fn new(
        ui: UiBorrow<'a>,
        controls: &'a ControlStore,
        wait: &'a WaitState,
        state: &'a ServerState,
        sinks: &'a SinkExecutor,
    ) -> Self {
        Self {
            ui,
            controls,
            wait,
            state,
            sinks,
        }
    }

    /// Returns the bindings `event_dispatch::fire` runs each event recipient through.
    pub fn sinks(self) -> &'a SinkExecutor {
        self.sinks
    }

    /// Returns the live presentation inputs.
    pub fn ui(self) -> UiBorrow<'a> {
        self.ui
    }

    /// Returns the control-mode state store.
    pub fn controls(self) -> &'a ControlStore {
        self.controls
    }

    /// Returns the live wait-for state.
    pub fn wait(self) -> &'a WaitState {
        self.wait
    }

    /// Returns the live server state.
    pub fn state(self) -> &'a ServerState {
        self.state
    }

    /// The server's timer table paired with the role's rank issuer and the turn's time.
    pub fn timers(self) -> ServerTimers<'a> {
        let mux = self.mux();
        Timers::new(
            self.state
                .timers(),
            mux.ranks(),
            mux.turn_time()
                .now(),
        )
    }

    /// Projects event inputs through the presentation bundle.
    pub fn events(self) -> EventsBorrow<'a> {
        self.ui
            .events()
    }

    /// Assembles control inputs from the same event bundle and control store.
    pub fn control(self) -> ControlBorrow<'a> {
        ControlBorrow::new(self.events(), self.controls)
    }

    /// Returns the live socket path from formatter inputs.
    pub fn socket_path(self) -> &'a RefCell<BString> {
        self.formats()
            .socket_path()
    }

    /// Lends concrete decoder inputs in their original construction order, with stack-local presentation.
    pub fn with_terminal_input<R>(self, client: ClientKey, use_input: impl FnOnce(TerminalInput<'_>) -> R) -> R {
        self.with_input(None, |input| use_input(TerminalInput::new(self, input, client)))
    }

    /// Assembles ordinary buffer mutations without reading options or borrowing storage.
    pub fn buffer_use_case(self) -> BufferUseCase<'a> {
        BufferUseCase::new(self)
    }

    /// Lends a stack-local presentation adapter, preserving writer construction and sampling order.
    pub fn with_input<R>(self, pane: Option<PaneKey>, use_borrow: impl FnOnce(InputBorrow<'_>) -> R) -> R {
        let presentation = PanePresentation::new(self);
        let replies = PaneReplies::new(self.mux());
        let formats = self.formats();
        let with_writer = |writer: writer_borrow::WriterBorrow<'_>| {
            use_borrow(InputBorrow::new(writer, &replies, formats.buffers(), &presentation))
        };
        match pane {
            Some(key) => self
                .ui
                .with_pane_writer(key, with_writer),
            None => self
                .ui
                .with_writer(with_writer),
        }
    }

    /// Projects visible-screen storage without taking any model or screen guard.
    pub fn visible_screens(self) -> VisibleScreens<'a> {
        let mux = self.mux();
        VisibleScreens::new(
            mux.mux(),
            self.ui
                .panes(),
            mux.screens(),
        )
    }

    /// Projects the existing model/process/screen pack without duplicating it in this bundle.
    pub fn mux(self) -> MuxBorrow<'a> {
        self.ui
            .mux()
    }

    /// Projects live client storage and queue/output facilities from the presentation pack.
    pub fn clients(self) -> ClientBorrow<'a> {
        self.ui
            .clients()
    }

    /// Projects formatter inputs without sampling formats or their option policy.
    pub fn formats(self) -> FormatBorrow<'a> {
        self.ui
            .formats()
    }
}
