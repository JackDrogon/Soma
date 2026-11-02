use std::cell::{Cell, RefCell};
use std::rc::Rc;

use soma_client::client::Client;
use soma_client::client_borrow::ClientBorrow;
use soma_emulator::emulator_state::EmulatorState;
use soma_emulator::input_borrow::InputBorrow;
use soma_emulator::pane_facts::PaneFacts;
use soma_emulator::screen_resources::ScreenResources;
use soma_emulator::writer_borrow::WriterBorrow;
use soma_events::events_borrow::EventsBorrow;
use soma_events::hooks::hook_monitor_registry::HookMonitorRegistry;
use soma_events::monitor::monitor_borrow::MonitorBorrow;
use soma_format::format_borrow::FormatBorrow;
use soma_grid::history_clock::HistoryClock;
use soma_grid::hyperlinks::HyperlinkStore;
use soma_id::mode_instance::ModeInstance;
use soma_id::model_key::{ClientKey, PaneKey, WindowKey};
use soma_mux::mux_borrow::MuxBorrow;
use soma_slots::companion_slots::CompanionSlots;
use soma_timer::timer_table::Timers;

use crate::client_view::ClientViewState;
use crate::client_view_store::ClientViewStore;
use crate::mode::mode_borrow::ModeBorrow;
use crate::pane::pane_ui::PaneUi;
use crate::pane_ui_state::PaneUiState;
use crate::prompt::history::PromptHistory;
use crate::prompt::prompt_borrow::PromptBorrow;
use crate::screen_dispatch::ScreenDispatch;
use crate::status::message_log::MessageLog;
use crate::ui_timer::{UiTimerTable, UiTimers};
use crate::window_ui::WindowUi;
use crate::window_ui_state::WindowUiState;

/// Live presentation stores and lower-context packs, assembled only by the composition root.
/// Copying this bundle does not borrow cells, sample policy or retain owners.
#[derive(Clone, Copy)]
pub struct UiBorrow<'a> {
    events: EventsBorrow<'a>,
    panes: &'a PaneUiState,
    windows: &'a WindowUiState,
    views: &'a ClientViewStore,
    history: &'a PromptHistory,
    message_log: &'a MessageLog,
    emulator: &'a EmulatorState,
    hyperlinks: &'a Rc<RefCell<HyperlinkStore>>,
    next_mode_instance: &'a Cell<u64>,
    timers: &'a UiTimerTable,
}

/// Composition-root inputs for one live presentation bundle.
#[derive(Clone, Copy)]
pub struct UiBorrowInit<'a> {
    /// Live event inputs providing access to lower-context format, client and mux state.
    pub events: EventsBorrow<'a>,
    /// Role-owned presentation records keyed by pane identity, separate from mux models.
    pub panes: &'a PaneUiState,
    /// Role-owned window menus and border-fill caches keyed by window identity.
    pub windows: &'a WindowUiState,
    /// Role-owned status, prompt and redraw records keyed by client identity.
    pub views: &'a ClientViewStore,
    /// Shared prompt history used for editing and acceptance across clients and panes.
    pub history: &'a PromptHistory,
    /// Retained server messages written by status messages and command execution.
    pub message_log: &'a MessageLog,
    /// Live emulator settings and parser state shared with the lower-context bundles.
    pub emulator: &'a EmulatorState,
    /// Hyperlink store shared by screen resources so cells retain consistent link identities.
    pub hyperlinks: &'a Rc<RefCell<HyperlinkStore>>,
    /// Role-wide mode identity counter, initialized to one and advanced for each new instance.
    pub next_mode_instance: &'a Cell<u64>,
    /// Window-offset and mode timers owned by the presentation layer.
    pub timers: &'a UiTimerTable,
}

impl<'a> UiBorrow<'a> {
    /// Assembles presentation inputs without borrowing stores or sampling policy.
    pub fn new(init: UiBorrowInit<'a>) -> Self {
        Self {
            events: init.events,
            panes: init.panes,
            windows: init.windows,
            views: init.views,
            history: init.history,
            message_log: init.message_log,
            emulator: init.emulator,
            hyperlinks: init.hyperlinks,
            next_mode_instance: init.next_mode_instance,
            timers: init.timers,
        }
    }

    /// The presentation timers with the role's shared rank issuer and the turn's time.
    pub fn timers(self) -> UiTimers<'a> {
        let mux = self.mux();
        Timers::new(
            self.timers,
            mux.ranks(),
            mux.turn_time()
                .now(),
        )
    }

    /// Returns the live event inputs and their lower-context bundle.
    pub fn events(self) -> EventsBorrow<'a> {
        self.events
    }

    /// Returns the pane presentation companions.
    pub fn panes(self) -> &'a PaneUiState {
        self.panes
    }

    /// Returns the window presentation companions.
    pub fn windows(self) -> &'a WindowUiState {
        self.windows
    }

    /// Returns the client presentation companions.
    pub fn views(self) -> &'a ClientViewStore {
        self.views
    }

    /// Returns the prompt history store.
    pub fn history(self) -> &'a PromptHistory {
        self.history
    }

    /// Returns the message log store.
    pub fn message_log(self) -> &'a MessageLog {
        self.message_log
    }

    /// Returns the live emulator state.
    pub fn emulator(self) -> &'a EmulatorState {
        self.emulator
    }

    /// Returns the shared hyperlink store.
    pub fn hyperlinks(self) -> &'a Rc<RefCell<HyperlinkStore>> {
        self.hyperlinks
    }

    /// Projects monitor inputs through the event bundle.
    pub fn monitors(self) -> MonitorBorrow<'a> {
        self.events
            .monitors()
    }

    /// Projects formatter inputs through the event bundle.
    pub fn formats(self) -> FormatBorrow<'a> {
        self.events
            .formats()
    }

    /// Projects client inputs through the event bundle.
    pub fn clients(self) -> ClientBorrow<'a> {
        self.events
            .clients()
    }

    /// Projects model, process and screen inputs through the event bundle.
    pub fn mux(self) -> MuxBorrow<'a> {
        self.events
            .mux()
    }

    /// Returns the hook monitor registrations from the event bundle.
    pub fn hook_monitors(self) -> &'a HookMonitorRegistry {
        self.events
            .hook_monitors()
    }

    /// Lends parser inputs for view-mode parsers with no pane owner or client requests.
    pub(crate) fn with_paneless_input<R>(self, f: impl FnOnce(InputBorrow<'_>) -> R) -> R {
        self.with_writer(|writer| {
            f(InputBorrow::paneless(
                self.emulator,
                writer,
                self.formats()
                    .buffers(),
            ))
        })
    }

    /// Lends a stack-local output dispatcher and live writer inputs for one synchronous write.
    pub fn with_writer<R>(self, f: impl FnOnce(WriterBorrow<'_>) -> R) -> R {
        let output = ScreenDispatch::new(self);
        let mux = self.mux();
        f(WriterBorrow::new(
            mux.screens(),
            self.emulator,
            mux.ranks(),
            mux.turn_time()
                .now(),
            &output,
            self.history_clock(),
            None,
        ))
    }

    /// Samples history time at this call, without retaining it across turns.
    pub(crate) fn history_clock(self) -> HistoryClock {
        let clients = self.clients();
        let formats = self.formats();
        HistoryClock {
            current_time: clients
                .clock()
                .now(),
            start_time_seconds: formats
                .start_time()
                .get()
                .as_second(),
        }
    }

    /// Lends mode inputs inside their writer scope, without sampling options or retaining owners.
    pub fn with_mode<R>(self, f: impl FnOnce(ModeBorrow<'_>) -> R) -> R {
        self.with_writer(|writer| f(ModeBorrow::new(self, writer)))
    }

    /// Projects live prompt-editing inputs without borrowing stores or sampling policy.
    pub fn prompt(self) -> PromptBorrow<'a> {
        PromptBorrow::new(self.formats(), self.history, self.panes)
    }

    /// Shares screen resources and samples the maintained key policy at this call.
    pub fn screen_resources(self) -> ScreenResources {
        ScreenResources {
            widths: Rc::clone(
                self.formats()
                    .widths(),
            ),
            characters: Rc::clone(
                self.formats()
                    .characters(),
            ),
            hyperlink_store: Rc::clone(self.hyperlinks),
            extended_keys: self
                .emulator
                .settings()
                .extended_keys,
        }
    }

    /// Samples stable pane values before a pane writer takes screen ownership.
    pub fn pane_facts(self, key: PaneKey) -> Option<PaneFacts> {
        self.mux()
            .with_registry(|registry| {
                let pane = registry.pane(key)?;
                let window_key = pane
                    .window_key()
                    .expect("writer pane has a window");
                let window = registry
                    .window_storage(window_key)
                    .expect("writer window is registered");
                let modes = pane.scrollbar_modes(registry, window);
                let alternate = self
                    .mux()
                    .screens()
                    .is_alternate(key);
                Some(PaneFacts {
                    id: pane.id(),
                    position: pane.position(),
                    size: pane.size(),
                    window: window_key,
                    window_size: window.size(),
                    window_pixels: window.pixels(),
                    scrollbar_visible: pane.scrollbar_visible(
                        window,
                        modes,
                        pane.scrollbar_facts()
                            .visible,
                        alternate,
                    ),
                    scrollbar_overlay: pane.scrollbar_overlay(window, modes, alternate),
                    mode_active: self
                        .with_pane_ui(key, |ui| {
                            ui.current_mode_id()
                                .is_some()
                        })
                        .unwrap_or(false),
                })
            })
    }

    /// Samples pane facts at the use-case boundary, then lends a pane-targeted writer.
    pub fn with_pane_writer<R>(self, key: PaneKey, f: impl FnOnce(WriterBorrow<'_>) -> R) -> R {
        let pane = self
            .pane_facts(key)
            .expect("writer pane is registered");
        self.with_writer(|writer| f(writer.for_pane(pane)))
    }

    /// Reads one window companion; debug builds reject nested reads of the same store.
    pub fn with_window_ui<R>(self, key: WindowKey, f: impl FnOnce(&WindowUi) -> R) -> Option<R> {
        debug_assert!(
            self.windows
                .records()
                .try_borrow_mut()
                .is_ok(),
            "nested window ui access"
        );
        let windows = self
            .windows
            .records()
            .borrow();
        Some(f(windows.get(key)?))
    }

    /// Mutates one window companion; callbacks and removed-owner destruction follow the borrow.
    pub fn with_window_ui_mut<R>(self, key: WindowKey, f: impl FnOnce(&mut WindowUi) -> R) -> Option<R> {
        let mut windows = self
            .windows
            .records()
            .borrow_mut();
        Some(f(windows.get_mut(key)?))
    }

    /// Reads one pane companion without allowing hidden nested access.
    pub fn with_pane_ui<R>(self, key: PaneKey, f: impl FnOnce(&PaneUi) -> R) -> Option<R> {
        self.with_pane_uis(|panes| Some(f(panes.get(key)?)))
    }

    /// Reports whether a registered pane currently has a mode; unregistered panes have none.
    pub fn pane_mode_active(self, pane: PaneKey) -> bool {
        self.with_pane_ui(pane, |ui| {
            ui.current_mode_id()
                .is_some()
        })
        .unwrap_or(false)
    }

    /// Reads related pane companions in one short borrow, without effects or same-store reentry.
    pub fn with_pane_uis<R>(self, f: impl FnOnce(&CompanionSlots<PaneKey, PaneUi>) -> R) -> R {
        self.panes
            .assert_unborrowed();
        let panes = self
            .panes
            .records()
            .borrow();
        f(&panes)
    }

    /// Mutates one pane companion; callbacks and removed-owner destruction follow the borrow.
    pub fn with_pane_ui_mut<R>(self, key: PaneKey, f: impl FnOnce(&mut PaneUi) -> R) -> Option<R> {
        let mut panes = self
            .panes
            .records()
            .borrow_mut();
        Some(f(panes.get_mut(key)?))
    }

    /// Reads one client companion without allowing hidden nested access.
    pub fn with_client_view<R>(self, key: ClientKey, f: impl FnOnce(&ClientViewState) -> R) -> Option<R> {
        self.views
            .assert_unborrowed();
        let views = self
            .views
            .records()
            .borrow();
        Some(f(views.get(key)?))
    }

    /// Mutates one client companion; callbacks and removed-owner destruction follow the borrow.
    pub fn with_client_view_mut<R>(
        self,
        key: ClientKey,
        f: impl FnOnce(&mut ClientViewState) -> R,
    ) -> Option<R> {
        let mut views = self
            .views
            .records()
            .borrow_mut();
        Some(f(views.get_mut(key)?))
    }

    /// Borrows client storage before its UI companion, returning `None` if either record is absent.
    /// The closure must finish before callbacks, format expansion or owner destruction.
    pub fn with_client_and_view_mut<R>(
        self,
        key: ClientKey,
        f: impl FnOnce(&mut Client, &mut ClientViewState) -> R,
    ) -> Option<R> {
        let state = self
            .clients()
            .clients();
        let mut clients = state
            .registry()
            .borrow_mut();
        let client = clients.client_mut(key)?;
        let mut views = self
            .views
            .records()
            .borrow_mut();
        Some(f(client, views.get_mut(key)?))
    }

    /// Allocates a mode identity which is never reused within this role.
    pub(crate) fn new_mode_instance(self) -> ModeInstance {
        // The sequence starts at one and cannot exhaust u64 within a process lifetime.
        let value = self
            .next_mode_instance
            .get();
        self.next_mode_instance
            .set(value + 1);
        ModeInstance::new(value).expect("mode instances start at 1")
    }
}

/// Test access to role-wide mode identity allocation and live history-clock sampling.
#[cfg(test)]
pub mod test_hooks {
    use super::{HistoryClock, ModeInstance, UiBorrow};

    /// Allocates a fresh mode instance identity within the role.
    pub fn new_mode_instance(ui: UiBorrow<'_>) -> ModeInstance {
        ui.new_mode_instance()
    }

    /// Samples the current history clock from the live UI inputs.
    pub fn history_clock(ui: UiBorrow<'_>) -> HistoryClock {
        ui.history_clock()
    }
}
