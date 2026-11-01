//! Presentation state of a server-side client: status line, message, prompt,
//! redraw cache and title. The UI companion store owns this state.
//! Callback owners held by prompts must be taken out of the registry guard
//! before their callbacks are run or the owners are closed or dropped.

use std::mem;

use bstr::{BStr, BString};
use soma_emulator::screen::progress::{ProgressBar, ProgressBarState};
use soma_platform::bytes::built_bytes;
use soma_runtime::deadlines::DeadlineDispatchOrder;

use crate::prompt::prompt::Prompt;
use crate::redraw::scene::RedrawScene;
use crate::status::status_line::StatusLine;

/// UI-owned client presentation state without terminal I/O or callback orchestration.
pub struct ClientViewState {
    title: Option<BString>,
    progress_bar: ProgressBar,
    redraw_scene: Option<Box<RedrawScene>>,
    status: StatusLine,
    status_deadline_order: Option<DeadlineDispatchOrder>,
    message_ignore_keys: bool,
    message_ignore_styles: bool,
    /// The status-line message this client is showing, owned here for as long
    /// as it is shown. `None` is "no message", which is what the status line
    /// tests before drawing; a message that happens to be empty is still a
    /// message, so it is `Some` with empty contents.
    message_string: Option<BString>,
    message_deadline_order: Option<DeadlineDispatchOrder>,
    prompt: Option<Box<Prompt>>,
}

impl Default for ClientViewState {
    /// Preserves empty client presentation values; status initialization stays in client creation.
    fn default() -> Self {
        Self {
            title: None,
            progress_bar: ProgressBar {
                state: ProgressBarState::PROGRESS_BAR_HIDDEN,
                progress: 0,
            },
            redraw_scene: None,
            status: StatusLine::default(),
            status_deadline_order: None,
            message_ignore_keys: false,
            message_ignore_styles: false,
            message_string: None,
            message_deadline_order: None,
            prompt: None,
        }
    }
}

impl ClientViewState {
    /// Commits changed title bytes and returns their terminal string, without emitting output.
    pub fn commit_title(&mut self, title: BString) -> Option<BString> {
        if self.title() == Some(BStr::new(title.as_slice())) {
            return None;
        }
        let title = self.set_title(title);
        Some(built_bytes(|writer| writer.bytes(title)))
    }

    /// Borrows the cached terminal title; expansion and output remain the caller's responsibility.
    pub(crate) fn title(&self) -> Option<&BStr> {
        self.title
            .as_ref()
            .map(|title| BStr::new(title.as_slice()))
    }

    /// Commits expanded title bytes and borrows them for the caller's terminal output.
    pub(crate) fn set_title(&mut self, title: BString) -> &BStr {
        BStr::new(
            self.title
                .insert(title)
                .as_slice(),
        )
    }

    /// Forgets the cached title without emitting a terminal title update.
    pub fn clear_title(&mut self) {
        self.title = None;
    }

    /// Copies the last reported progress state, including its hidden sentinel.
    pub fn progress_bar(&self) -> ProgressBar {
        self.progress_bar
    }

    /// Commits the pane's progress snapshot without issuing terminal output.
    pub fn set_progress_bar(&mut self, progress: ProgressBar) {
        self.progress_bar = progress;
    }

    /// Borrows the cached redraw scene without exposing its owned allocation.
    pub fn redraw_scene(&self) -> Option<&RedrawScene> {
        self.redraw_scene
            .as_deref()
    }

    /// Detaches the cached scene for use outside the client registry borrow.
    pub fn take_redraw_scene(&mut self) -> Option<Box<RedrawScene>> {
        self.redraw_scene
            .take()
    }

    /// Replaces the cached scene after redraw has resolved the current layout.
    pub(crate) fn cache_redraw_scene(&mut self, scene: Box<RedrawScene>) {
        self.redraw_scene = Some(scene);
    }

    /// Borrows status storage for a non-reentrant read while this view remains borrowed.
    pub fn status_line(&self) -> &StatusLine {
        &self.status
    }

    /// Lends status storage for mutation without running callbacks through the client.
    pub fn status_line_mut(&mut self) -> &mut StatusLine {
        &mut self.status
    }

    /// Detaches status storage so drawing can proceed after the registry guard ends.
    pub(crate) fn take_status(&mut self) -> StatusLine {
        mem::take(&mut self.status)
    }

    /// Restores the detached status storage after its writer has finished and been dropped.
    pub(crate) fn restore_status(&mut self, status: StatusLine) {
        self.status = status;
    }

    /// Borrows the active status message without conflating an empty message
    /// with `None` (no message); storage remains owned by the client.
    pub fn message_string(&self) -> Option<&BStr> {
        self.message_string
            .as_ref()
            .map(|message| BStr::new(message.as_slice()))
    }

    /// Whether the active message is drawn literally rather than interpreting styles.
    pub(crate) fn message_ignore_styles(&self) -> bool {
        self.message_ignore_styles
    }

    /// Whether key input must leave the active message visible.
    pub fn message_ignore_keys(&self) -> bool {
        self.message_ignore_keys
    }

    /// Shows a status message; `None` keeps the key policy of a message that waits for a key press.
    pub(crate) fn show_message(&mut self, text: BString, ignore_keys: Option<bool>, ignore_styles: bool) {
        self.message_string = Some(text);
        if let Some(ignore_keys) = ignore_keys {
            self.message_ignore_keys = ignore_keys;
        }
        self.message_ignore_styles = ignore_styles;
    }

    /// Releases the shown message, reporting whether there was one.
    pub fn clear_message(&mut self) -> bool {
        self.message_string
            .take()
            .is_some()
    }

    /// Borrows the active status prompt without exposing its owned allocation.
    pub fn prompt(&self) -> Option<&Prompt> {
        self.prompt
            .as_deref()
    }

    /// Mutably borrows the active status prompt for one non-reentrant operation.
    pub(crate) fn prompt_mut(&mut self) -> Option<&mut Prompt> {
        self.prompt
            .as_deref_mut()
    }

    /// Owns the prepared prompt; callers must detach any old callback owner before replacement.
    pub(crate) fn install_prompt(&mut self, prompt: Box<Prompt>) {
        self.prompt = Some(prompt);
    }

    /// Detaches the prompt so its callbacks and destruction can run outside the registry guard.
    pub(crate) fn take_prompt(&mut self) -> Option<Box<Prompt>> {
        self.prompt
            .take()
    }

    /// Stable tie-break order for status deadlines, absent before registration.
    pub(crate) fn status_deadline_order(&self) -> Option<DeadlineDispatchOrder> {
        self.status_deadline_order
    }

    /// Records the registered status deadline's order without arming it.
    pub fn set_status_deadline_order(&mut self, order: DeadlineDispatchOrder) {
        self.status_deadline_order = Some(order);
    }

    /// Stable tie-break order for message expiry, absent before registration.
    pub(crate) fn message_deadline_order(&self) -> Option<DeadlineDispatchOrder> {
        self.message_deadline_order
    }

    /// Records the message deadline's order without changing message visibility.
    pub fn set_message_deadline_order(&mut self, order: DeadlineDispatchOrder) {
        self.message_deadline_order = Some(order);
    }
}

/// Exposes private status-prompt, message and title operations to other crates' test fixtures.
#[cfg(test)]
pub mod test_hooks {
    use super::{BStr, BString, ClientViewState, Prompt};

    /// Installs the client's prepared status prompt.
    pub fn install_prompt(view: &mut ClientViewState, prompt: Box<Prompt>) {
        view.install_prompt(prompt);
    }

    /// Shows a status message with its key and style policies.
    pub fn show_message(
        view: &mut ClientViewState,
        text: BString,
        ignore_keys: Option<bool>,
        ignore_styles: bool,
    ) {
        view.show_message(text, ignore_keys, ignore_styles);
    }

    /// The client's cached terminal title.
    pub fn title(view: &ClientViewState) -> Option<&BStr> {
        view.title()
    }

    /// Detaches the client's status prompt.
    pub fn take_prompt(view: &mut ClientViewState) -> Option<Box<Prompt>> {
        view.take_prompt()
    }

    /// Commits expanded terminal title bytes.
    pub fn set_title(view: &mut ClientViewState, title: BString) -> &BStr {
        view.set_title(title)
    }

    /// Whether the status message is drawn literally.
    pub fn message_ignore_styles(view: &ClientViewState) -> bool {
        view.message_ignore_styles()
    }
}

#[cfg(test)]
mod tests {
    use bstr::{BStr, BString};
    use soma_emulator::screen::progress::ProgressBarState;
    use soma_runtime::deadlines::DeadlineDispatchOrder;

    use super::ClientViewState;

    mod client_view_values {
        use bstr::{BStr, BString};
        use soma_client::client::Client;
        use soma_client::client_appearance::ClientAppearance;
        use soma_emulator::screen::progress::{ProgressBar, ProgressBarState};
        use soma_kernel::colour::colour::{Colour, ThemeColour};
        use soma_kernel::theme::ClientTheme;

        use crate::client_view::ClientViewState;
        use crate::test_fixtures::UiFixture;

        #[test]
        fn title_progress_and_theme_round_trip_without_output() {
            let fixture = UiFixture::new();
            let key = fixture.client(b"theme");
            let clients = fixture
                .borrow()
                .clients();
            let mut view = ClientViewState::default();

            assert_eq!(view.set_title(BString::from(b"title\xff")), BStr::new(b"title\xff"));
            assert_eq!(view.title(), Some(BStr::new(b"title\xff")));
            assert_eq!(view.set_title(BString::default()), BStr::new(b""));
            assert_eq!(view.title(), Some(BStr::new(b"")));
            view.clear_title();
            assert_eq!(view.title(), None);

            view.set_progress_bar(ProgressBar {
                state: ProgressBarState::PROGRESS_BAR_NORMAL,
                progress: 137,
            });
            assert_eq!(
                view.progress_bar()
                    .state,
                ProgressBarState::PROGRESS_BAR_NORMAL
            );
            assert_eq!(
                view.progress_bar()
                    .progress,
                137
            );

            ClientAppearance::new(clients.clients(), key).commit_theme(ClientTheme::THEME_DARK);
            for colour in ThemeColour::ALL {
                Client::set_format_theme_colour(clients.clients(), key, colour, Colour::Default);
            }
            Client::set_format_theme_colour(clients.clients(), key, ThemeColour::Blue, Colour::Unset);
            clients.with_clients(|clients| {
                let client = clients
                    .client(key)
                    .unwrap();
                assert_eq!(client.theme(), ClientTheme::THEME_DARK);
                for colour in ThemeColour::ALL {
                    assert_eq!(
                        client
                            .colour_escape_facts(Colour::Theme(colour))
                            .theme_colour
                            .unwrap(),
                        if colour == ThemeColour::Blue {
                            Colour::Unset
                        } else {
                            Colour::Default
                        }
                    );
                }
            });
        }
    }

    #[test]
    fn default_matches_empty_client_presentation_state() {
        let view = ClientViewState::default();

        assert_eq!(view.title(), None);
        assert_eq!(
            view.progress_bar()
                .state,
            ProgressBarState::PROGRESS_BAR_HIDDEN
        );
        assert_eq!(
            view.progress_bar()
                .progress,
            0
        );
        assert!(
            view.redraw_scene()
                .is_none()
        );
        assert!(
            view.status_line()
                .is_base_screen_active()
        );
        assert_eq!(
            view.status_line()
                .prompt_column(),
            0
        );
        assert_eq!(view.status_deadline_order(), None);
        assert!(!view.message_ignore_keys());
        assert!(!view.message_ignore_styles());
        assert_eq!(view.message_string(), None);
        assert_eq!(view.message_deadline_order(), None);
        assert!(
            view.prompt()
                .is_none()
        );
    }

    #[test]
    fn deadline_orders_round_trip_without_arming_timers() {
        let mut view = ClientViewState::default();
        let [status, message] = [1, 3].map(|rank| DeadlineDispatchOrder::new(rank).unwrap());

        view.set_status_deadline_order(status);
        view.set_message_deadline_order(message);

        assert_eq!(view.status_deadline_order(), Some(status));
        assert_eq!(view.message_deadline_order(), Some(message));
    }

    #[test]
    fn message_preserves_empty_presence_and_unspecified_key_policy() {
        let mut view = ClientViewState::default();

        view.show_message(BString::from(b"message\xff"), Some(true), true);
        assert_eq!(view.message_string(), Some(BStr::new(b"message\xff")));
        assert!(view.message_ignore_keys());
        assert!(view.message_ignore_styles());

        view.show_message(BString::default(), None, false);
        assert_eq!(view.message_string(), Some(BStr::new(b"")));
        assert!(view.message_ignore_keys());
        assert!(!view.message_ignore_styles());
        assert!(view.clear_message());
        assert_eq!(view.message_string(), None);
        assert!(view.message_ignore_keys());
        assert!(!view.clear_message());

        view.show_message(BString::default(), Some(false), true);
        assert!(!view.message_ignore_keys());
        assert!(view.clear_message());
        assert!(view.message_ignore_styles());
    }

    #[test]
    fn absent_prompt_access_and_take_remain_empty() {
        let mut view = ClientViewState::default();

        assert!(
            view.prompt()
                .is_none()
        );
        assert!(
            view.prompt_mut()
                .is_none()
        );
        assert!(
            view.take_prompt()
                .is_none()
        );
        assert!(
            view.take_prompt()
                .is_none()
        );
    }

    #[test]
    fn absent_redraw_scene_access_and_take_remain_empty() {
        let mut view = ClientViewState::default();

        assert!(
            view.redraw_scene()
                .is_none()
        );
        assert!(
            view.take_redraw_scene()
                .is_none()
        );
        assert!(
            view.take_redraw_scene()
                .is_none()
        );
    }

    #[test]
    fn status_take_leaves_default_and_restore_preserves_detached_changes() {
        let mut view = ClientViewState::default();
        view.status_line_mut()
            .record_prompt_column(17);

        let mut status = view.take_status();
        assert_eq!(status.prompt_column(), 17);
        assert_eq!(
            view.status_line()
                .prompt_column(),
            0
        );
        assert!(
            view.status_line()
                .is_base_screen_active()
        );
        status.record_prompt_column(29);
        view.restore_status(status);

        assert_eq!(
            view.status_line()
                .prompt_column(),
            29
        );
    }
}
