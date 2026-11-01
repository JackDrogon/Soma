use std::rc::Rc;

use soma_client::client_pins::ClientPins;
use soma_config::config_globals::ConfigGlobals;
use soma_config::key_bindings::key_bindings::KeyBindings;
use soma_config::options::option_owner::OptionOwner;
use soma_emulator::screen_resources::ScreenResources;
use soma_emulator::style_links::StyleHyperlinkStore;
use soma_emulator::writer_borrow::WriterBorrow;
use soma_events::event_dispatch_state::EventDispatchState;
use soma_format::format_borrow::FormatBorrow;
use soma_kernel::root_id::RootId;
use soma_mux::mux_state::MuxState;
use soma_mux::options::option_view::OptionView;
use soma_platform::text_diagnostics::LoggedCharacterTable;
use soma_text::width::width_table::WidthTable;
use soma_time::time_locale::TimeLocale;

use crate::pane_ui_state::PaneUiState;
use crate::prompt::prompt_borrow::PromptBorrow;
use crate::ui_borrow::UiBorrow;

/// Live mode inputs, copied without borrowing stores, sampling options or retaining owners.
#[derive(Clone, Copy)]
pub struct ModeBorrow<'a> {
    ui: UiBorrow<'a>,
    writer: WriterBorrow<'a>,
}

impl<'a> ModeBorrow<'a> {
    /// Assembles live mode inputs inside their writer scope.
    pub fn new(ui: UiBorrow<'a>, writer: WriterBorrow<'a>) -> Self {
        Self {
            ui,
            writer,
        }
    }

    /// Returns the writer borrowed for this mode scope.
    pub fn writer(self) -> WriterBorrow<'a> {
        self.writer
    }

    /// Returns the pane presentation companions.
    pub fn panes(self) -> &'a PaneUiState {
        self.ui
            .panes()
    }

    /// Returns the live model state through presentation inputs.
    pub fn mux(self) -> &'a MuxState {
        self.ui
            .mux()
            .mux()
    }

    /// Returns live global configuration through presentation inputs.
    pub fn globals(self) -> &'a ConfigGlobals {
        self.ui
            .mux()
            .globals()
    }

    /// Returns the live key binding tables.
    pub fn bindings(self) -> &'a KeyBindings {
        self.ui
            .clients()
            .bindings()
    }

    /// Returns the identity of this role's root.
    pub fn root(self) -> RootId {
        self.ui
            .clients()
            .root()
    }

    /// Returns the shared width table.
    pub fn widths(self) -> &'a Rc<WidthTable> {
        self.ui
            .formats()
            .widths()
    }

    /// Returns the shared character diagnostics table.
    pub fn characters(self) -> &'a Rc<LoggedCharacterTable> {
        self.ui
            .formats()
            .characters()
    }

    /// Returns the style hyperlink store.
    pub fn style_links(self) -> &'a StyleHyperlinkStore {
        self.ui
            .formats()
            .style_links()
    }

    /// Returns the live event dispatch state.
    pub fn events(self) -> &'a EventDispatchState {
        self.ui
            .events()
            .dispatch()
    }

    /// Returns the role's startup time locale.
    pub fn time_locale(self) -> &'a TimeLocale {
        self.ui
            .formats()
            .time_locale()
    }

    /// Returns live formatter inputs through the presentation bundle.
    pub fn formats(self) -> FormatBorrow<'a> {
        self.ui
            .formats()
    }

    /// Projects client pin operations from the live client inputs.
    pub fn client_pins(self) -> ClientPins<'a> {
        self.ui
            .clients()
            .pins()
    }

    /// Lends the same live prompt inputs at their point of use, without retaining a recursive bundle.
    pub fn prompt_borrow(self) -> PromptBorrow<'a> {
        self.ui
            .prompt()
    }

    /// Binds a live option lookup to an owner without sampling values or retaining a store borrow.
    pub fn options(self, owner: OptionOwner) -> OptionView<'a> {
        self.ui
            .formats()
            .options(owner)
    }

    /// Copies maintained emulator key policy while sharing the role's original resources.
    pub fn screen_resources(self) -> ScreenResources {
        self.ui
            .screen_resources()
    }
}

#[cfg(test)]
mod tests {
    use crate::test_fixtures::UiFixture;

    #[test]
    fn prompt_inputs_share_owners_without_borrowing_live_stores() {
        use std::ptr;
        let fixture = UiFixture::new();
        let direct = fixture
            .borrow()
            .prompt();
        let _options = direct
            .globals()
            .global_options()
            .borrow_mut();
        let _models = direct
            .mux()
            .registry()
            .borrow_mut();
        let _panes = direct
            .panes()
            .records()
            .borrow_mut();

        fixture
            .borrow()
            .with_mode(|modes| {
                let input = modes.prompt_borrow();

                assert!(ptr::eq(input.widths(), direct.widths()));
                assert!(ptr::eq(input.characters(), direct.characters()));
                assert!(ptr::eq(input.globals(), direct.globals()));
                assert!(ptr::eq(input.mux(), direct.mux()));
                assert!(ptr::eq(input.buffers(), direct.buffers()));
                assert!(ptr::eq(input.history(), direct.history()));
                assert!(ptr::eq(input.panes(), direct.panes()));
            });
    }
}
