use std::cell::Cell as ValueCell;
use std::rc::Rc;

use bstr::BString;
use soma_config::options::option_owner::OptionOwner;
use soma_format::format_borrow::FormatBorrow;
use soma_kernel::client_flags::ClientFlags;
use soma_kernel::key::key::Key;
use soma_kernel::model_key::{ClientKey, PaneKey};
use soma_kernel::mouse::{MouseEvent, mouse_button};
use soma_kernel::queue_item;
use soma_kernel::target::ResolvedTarget;

use crate::prompt;
use crate::prompt::continuation::{PromptClient, PromptContinuation};
use crate::prompt::identity::PromptIdentity;
use crate::prompt::options::PromptOptions;
use crate::prompt::prompt::{Prompt, PromptKeyResult};
use crate::prompt::prompt_borrow::PromptBorrow;
use crate::prompt::prompt_flags::PromptFlags;
use crate::prompt::prompt_input::{PromptFire, PromptInput, PromptKeyAction};
use crate::prompt::prompt_kind::PromptKind;
use crate::ui_borrow::UiBorrow;

/// Borrowed creation inputs for a pane-owned prompt; installation copies message and input bytes.
/// The optional target is an owned command-target snapshot, not a model lifetime pin.
#[derive(Default)]
pub struct PanePromptSpec<'a> {
    /// Target snapshot for prompt format expansion, without retaining model objects.
    pub target: Option<ResolvedTarget>,
    /// Prompt label bytes copied during installation.
    pub message: &'a [u8],
    /// Initial editable input bytes copied during installation.
    pub input: &'a [u8],
    /// Input, formatting and acceptance policies for the new prompt.
    pub flags: PromptFlags,
    /// Prompt category used for history and lifecycle notifications.
    pub kind: PromptKind,
}

/// Shared pane-prompt metadata, mirroring `struct window_pane_prompt` without owning its callbacks.
/// The pane and callbacks share its identity; the client key is transiently replaced during key dispatch,
/// and cleanup clears the pane's metadata only when that same identity is still installed.
pub struct PanePrompt {
    client: ValueCell<Option<ClientKey>>,
    kind: PromptKind,
}

impl PanePrompt {
    /// Creates metadata shared by the pane and prompt callbacks, initially naming the opening client.
    pub(crate) fn new(client: Option<ClientKey>, kind: PromptKind) -> Self {
        Self {
            client: ValueCell::new(client),
            kind,
        }
    }

    /// Returns the opening kind retained for the closed notification after ownership is removed.
    pub fn kind(&self) -> PromptKind {
        self.kind
    }

    /// Reads the transient input client at the original delivery point.
    pub fn client(&self) -> Option<ClientKey> {
        self.client
            .get()
    }
}

/// Pane input result and the identity-checked close decision to settle immediately in the caller.
pub struct PaneKeyOutcome {
    /// Dispatch result telling the caller whether the prompt consumed the key.
    pub result: PromptKeyResult,
    /// Requests caller-side clearing only if the original prompt identity still matches.
    pub close: bool,
}

impl PaneKeyOutcome {
    /// Leaves the prompt open and allows subsequent handlers to process the key.
    pub const NOT_HANDLED: Self = Self {
        result: PromptKeyResult::PROMPT_KEY_NOT_HANDLED,
        close: false,
    };
}

/// Prompt operations keep pane ownership visible across reentrant input and cleanup.
pub struct PanePrompts<'a> {
    ui: UiBorrow<'a>,
    input: PromptBorrow<'a>,
}

/// Synchronous edit closure borrowed only while the pane's current prompt is exclusively accessible.
type PromptEdit<'a> = &'a mut (dyn FnMut(&mut Prompt) + 'a);

/// Port of `window_pane_set_prompt()`'s scope selection, sampled before reentrant old-prompt cleanup.
pub fn prompt_option_scope(formats: FormatBorrow<'_>, client: Option<ClientKey>) -> OptionOwner {
    let session = formats.with_clients(|clients| {
        let client = clients.client(client?)?;
        client.session_key()
    });
    match session {
        Some(session) => OptionOwner::Session(session),
        None => OptionOwner::GlobalSession,
    }
}

/// Port of `window_pane_prompt_key()`'s `status_at_line(c) == 0` projection.
fn prompt_row_is_top(formats: FormatBorrow<'_>, client: Option<ClientKey>) -> bool {
    formats.with_registry_and_clients(|models, clients| {
        let Some(client) = client.and_then(|key| clients.client(key)) else {
            return false;
        };
        if client
            .flags()
            .intersects(ClientFlags::STATUS_OFF | ClientFlags::CONTROL)
        {
            return false;
        }
        client
            .session_key()
            .and_then(|key| models.session(key))
            .is_some_and(|session| session.status_at() == 0)
    })
}

impl<'a> PanePrompts<'a> {
    /// Creates an owner-operation view without retaining any pane or prompt.
    pub fn new(ui: UiBorrow<'a>, input: PromptBorrow<'a>) -> Self {
        Self {
            ui,
            input,
        }
    }

    /// Builds an input adapter that resolves the pane's current prompt afresh for each synchronous edit.
    /// Missing panes/prompts skip the edit; user callback orchestration belongs to `PromptInput` outside this borrow.
    pub fn input(&self, key: PaneKey) -> PromptInput<'a, impl FnMut(PromptEdit<'_>)> {
        let input = self.input;
        PromptInput::new(input, move |edit: PromptEdit<'_>| {
            let mut panes = input
                .panes()
                .records()
                .borrow_mut();
            if let Some(ui) = panes.get_mut(key)
                && let Some(prompt) = ui.prompt_mut()
            {
                edit(prompt);
            }
        })
    }

    /// Port of `window_pane_set_prompt()`'s installation and initial incremental input, without notifications.
    /// The caller clears the old prompt first and supplies the scope sampled before that cleanup.
    /// The pane must remain registered through commit; replaced prompts are freed outside owner borrows.
    /// Input is synchronously borrowed (`None` means cancellation); cleanup forgets matching metadata before `on_free`.
    pub fn install(
        &self,
        pane_key: PaneKey,
        client: Option<ClientKey>,
        scope: OptionOwner,
        spec: PanePromptSpec<'_>,
        continuation: PromptContinuation,
        waiting_item: Option<queue_item::QueueItemId>,
    ) -> Option<PromptFire> {
        // Step 1: read the sampled scope's options at the original post-cleanup point.
        let input = self.input;
        let mut options = PromptOptions {
            target: spec.target,
            prompt: BString::from(spec.message),
            input: BString::from(spec.input),
            flags: spec.flags,
            kind: spec.kind,
            ..PromptOptions::from_options(input.formats(), scope)
        };
        let data = Rc::new(PanePrompt::new(client, spec.kind));
        options.continuation = Some(continuation);
        options.waiting_item = waiting_item;
        options.client = PromptClient::Pane {
            pane: pane_key,
            data: Rc::clone(&data),
        };
        // Step 2: publish the new owner before dropping any prompt installed by cleanup.
        let prompt = Prompt::new(input, options);
        let replaced = {
            let mut panes = input
                .panes()
                .records()
                .borrow_mut();
            let ui = panes
                .get_mut(pane_key)
                .expect("prompt pane disappeared");
            let replaced = ui.take_prompt();
            let _ = ui.install_prompt(prompt, data);
            replaced
        };
        {
            input
                .mux()
                .assert_registry_unborrowed();
            let registry = input
                .mux()
                .registry()
                .borrow();
            registry
                .pane(pane_key)
                .expect("prompt pane disappeared");
            input
                .formats()
                .pane_screens()
                .mark_redraw(pane_key);
        }
        // Cleanup may have installed another prompt; its release must not run under the commit borrow.
        if let Some((replaced, _)) = replaced {
            replaced
                .free()
                .release(
                    self.ui
                        .clients()
                        .queue(),
                    self.ui
                        .clients()
                        .pins(),
                    input.panes(),
                );
        }
        // Step 3: initial incremental input precedes the synchronous opened notification.
        self.input(pane_key)
            .incremental_start()
    }

    /// Port of `window_pane_update_prompt()`: replaces an existing message and format-expanded input, then marks redraw.
    /// Missing panes/prompts are ignored; input expansion runs outside the UI borrow and commit rechecks presence.
    pub fn update(&self, key: PaneKey, message: &[u8], input: &[u8]) {
        let target = {
            let mut panes = self
                .input
                .panes()
                .records()
                .borrow_mut();
            panes
                .get_mut(key)
                .and_then(|ui| {
                    let prompt = ui.prompt_mut()?;
                    let target = prompt.update_target();
                    prompt.set_message(message);
                    Some(target)
                })
        };
        let Some((target, no_format)) = target else { return };
        let input = prompt::prompt::prompt_update_input(
            self.input
                .formats(),
            &target,
            no_format,
            input,
        );
        let updated = {
            let mut panes = self
                .input
                .panes()
                .records()
                .borrow_mut();
            panes
                .get_mut(key)
                .map(|ui| {
                    if let Some(prompt) = ui.prompt_mut() {
                        prompt.update_input(
                            self.input
                                .widths(),
                            &input,
                        );
                        return true;
                    }
                    false
                })
        };
        if updated == Some(true) {
            self.input
                .mux()
                .assert_registry_unborrowed();
            let mut registry = self
                .input
                .mux()
                .registry()
                .borrow_mut();
            if let Some(pane) = registry.pane_mut(key) {
                self.input
                    .formats()
                    .pane_screens()
                    .mark_redraw(pane.model_key());
            }
        }
    }

    /// Port of `window_pane_prompt_key()`: dispatches keyboard input or eligible left clicks on the prompt row.
    /// Temporarily records the input client, then rechecks prompt identity after reentrant callbacks.
    /// Missing prompts and rejected mouse events return `PROMPT_KEY_NOT_HANDLED`; only the same prompt
    /// is eligible for caller-side clearing on explicit close or closed state, preserving reentrant replacements.
    pub fn key(
        &self,
        pane_key: PaneKey,
        client: Option<ClientKey>,
        key: Key,
        mouse: Option<&MouseEvent>,
    ) -> (Option<Rc<PromptIdentity>>, PromptKeyAction, i32) {
        // Step 1: sample geometry and bind this key's client to the original prompt identity.
        let input = self.input;
        let mouse_valid = key.is_mouse()
            && mouse.is_some_and(|mouse| {
                mouse.button & mouse_button::BUTTON_MASK == mouse_button::LEFT
                    && mouse.button & mouse_button::DRAG == 0
            });
        let size = {
            let models = input
                .mux()
                .borrow_registry();
            models
                .pane(pane_key)
                .map(|pane| pane.size())
        };
        let Some(size) = size else {
            return (None, PromptKeyAction::Finished(PromptKeyResult::PROMPT_KEY_NOT_HANDLED), 0);
        };
        let top = mouse_valid && prompt_row_is_top(input.formats(), client);
        let identity = {
            let panes = input
                .panes()
                .records()
                .borrow();
            panes
                .get(pane_key)
                .and_then(|ui| {
                    let prompt = ui.prompt()?;
                    if let Some(data) = ui.prompt_data() {
                        data.client
                            .set(client);
                    }
                    Some(prompt.identity())
                })
        };
        let Some(identity) = identity else {
            return (None, PromptKeyAction::Finished(PromptKeyResult::PROMPT_KEY_NOT_HANDLED), 0);
        };
        // Step 2: dispatch only eligible prompt-row clicks, without holding owner borrows.
        let position = if mouse_valid {
            let registry = input
                .mux()
                .borrow_registry();
            let pane = registry
                .pane(pane_key)
                .expect("prompt pane is registered");
            mouse.and_then(|mouse| pane.mouse_position(mouse, false))
        } else {
            None
        };
        let mut redraw = 0;
        let result = if key.is_mouse() {
            match (mouse, position) {
                (Some(mouse), Some((x, y)))
                    if mouse.button & mouse_button::BUTTON_MASK == mouse_button::LEFT
                        && mouse.button & mouse_button::DRAG == 0
                        && y == if top { 0 } else { size.height - 1 } =>
                {
                    PromptKeyAction::Finished(
                        self.input(pane_key)
                            .mouse(x, 0, size.width, &mut redraw),
                    )
                }
                _ => PromptKeyAction::Finished(PromptKeyResult::PROMPT_KEY_NOT_HANDLED),
            }
        } else {
            self.input(pane_key)
                .handle_key(key, &mut redraw)
        };
        // Step 3: callbacks may replace the prompt; finalize only the identity we dispatched to.
        (Some(identity), result, redraw)
    }

    /// Completes `window_pane_prompt_key()` after callbacks, preserving any reentrant replacement.
    /// Clears the transient client only on the original identity; redraw precedes the returned close decision.
    pub fn finish_key(
        &self,
        pane_key: PaneKey,
        identity: &Rc<PromptIdentity>,
        result: PromptKeyResult,
        redraw: i32,
    ) -> PaneKeyOutcome {
        let snapshot = {
            let panes = self
                .input
                .panes()
                .records()
                .borrow();
            panes
                .get(pane_key)
                .map(|ui| {
                    let same = ui
                        .prompt()
                        .is_some_and(|prompt| prompt.has_identity(identity));
                    if same && let Some(data) = ui.prompt_data() {
                        data.client
                            .set(None);
                    }
                    (
                        same,
                        same && (result == PromptKeyResult::PROMPT_KEY_CLOSE
                            || ui
                                .prompt()
                                .is_some_and(Prompt::is_closed)),
                    )
                })
        };
        if let Some((same, _)) = snapshot
            && (redraw != 0 || !same)
        {
            self.input
                .mux()
                .assert_registry_unborrowed();
            let mut registry = self
                .input
                .mux()
                .registry()
                .borrow_mut();
            if let Some(pane) = registry.pane_mut(pane_key) {
                self.input
                    .formats()
                    .pane_screens()
                    .mark_redraw(pane.model_key());
            }
        }
        PaneKeyOutcome {
            result,
            close: snapshot.is_some_and(|(_, close)| close),
        }
    }
}

/// Constructs pane-prompt metadata with a chosen opening client and prompt category for fixtures.
#[cfg(test)]
pub mod test_hooks {
    use super::{ClientKey, PanePrompt, PromptKind};

    /// Creates shared pane-prompt metadata for the opening client and kind.
    pub fn new(client: Option<ClientKey>, kind: PromptKind) -> PanePrompt {
        PanePrompt::new(client, kind)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell as Flag;

    use super::*;
    use crate::test_fixtures::{UiFixture, inert_prompt_continuation};

    #[test]
    fn live_projection_preserves_dead_and_absent_client_semantics() {
        use soma_client::client_view::ClientView;
        let fixture = UiFixture::new();
        let ui = fixture.borrow();
        let clients = ui.clients();
        let client = fixture.client_with(b"dead", ClientFlags::DEAD, None);
        assert!(clients.with_clients(|clients| {
            clients
                .client(client)
                .is_some()
        }));
        assert_eq!(prompt_option_scope(ui.formats(), Some(client)), OptionOwner::GlobalSession);
        assert!(!prompt_row_is_top(ui.formats(), Some(client)));
        clients.with_clients_mut(|clients| {
            assert!(clients.detach_client(client));
        });
        ClientView::new(clients, client).release();
        let removed = clients.with_clients_mut(|clients| {
            clients
                .remove_client(client)
                .expect("fixture client is unpinned")
        });
        drop(removed);
        assert!(!clients.with_clients(|clients| {
            clients
                .client(client)
                .is_some()
        }));
        assert!(!prompt_row_is_top(ui.formats(), Some(client)));
        assert!(!prompt_row_is_top(ui.formats(), None));
    }

    #[test]
    fn prompt_row_projection_reads_current_flags_and_session_geometry() {
        let fixture = UiFixture::new();
        let ui = fixture.borrow();
        let session = fixture.session(b"prompt");
        let client = fixture.client_with(b"prompt", ClientFlags::empty(), Some(session));
        assert_eq!(prompt_option_scope(ui.formats(), Some(client)), OptionOwner::Session(session));
        for (flags, at, expected) in [
            (ClientFlags::empty(), 0, true),
            (ClientFlags::empty(), 1, false),
            (ClientFlags::STATUS_OFF, 0, false),
            (ClientFlags::CONTROL, 0, false),
            (ClientFlags::DEAD, 0, true),
        ] {
            ui.clients()
                .with_registry_and_clients_mut(|models, clients| {
                    models
                        .session_mut(session)
                        .unwrap()
                        .set_status_geometry(1, at);
                    clients
                        .client_mut(client)
                        .unwrap()
                        .apply_flags(flags, ClientFlags::all() - flags);
                });
            assert_eq!(prompt_row_is_top(ui.formats(), Some(client)), expected);
        }
    }

    mod teardown {
        use soma_kernel::geometry::Size;

        use super::*;

        /// Free forgets the pane's metadata only while it still names this prompt, then runs the caller's free.
        #[test]
        fn free_only_forgets_matching_metadata_before_next() {
            use crate::prompt::continuation::PromptClient;
            use crate::test_fixtures;
            let fixture = UiFixture::new();
            let ui = fixture.borrow();
            let pane = test_fixtures::pane(ui, Size::default());
            let stale = Rc::new(PanePrompt::new(None, PromptKind::PROMPT_TYPE_COMMAND));
            let current = Rc::new(PanePrompt::new(None, PromptKind::PROMPT_TYPE_COMMAND));
            let prompt = Prompt::new(
                ui.prompt(),
                PromptOptions {
                    continuation: Some(inert_prompt_continuation()),
                    ..Default::default()
                },
            );
            ui.with_pane_ui_mut(pane, |ui| ui.install_prompt(prompt, Rc::clone(&current)));
            let free = |identity: &Rc<PanePrompt>| {
                let prompt = Prompt::new(
                    ui.prompt(),
                    PromptOptions {
                        continuation: Some(inert_prompt_continuation()),
                        client: PromptClient::Pane {
                            pane,
                            data: Rc::clone(identity),
                        },
                        ..Default::default()
                    },
                );
                prompt
                    .free()
                    .release(
                        ui.clients()
                            .queue(),
                        ui.clients()
                            .pins(),
                        ui.prompt()
                            .panes(),
                    );
            };
            let expected = Rc::clone(&current);
            let called = Rc::new(Flag::new(0));
            let stale_called = Rc::clone(&called);
            free(&stale);
            ui.with_pane_ui(pane, |ui| {
                assert!(Rc::ptr_eq(
                    ui.prompt_data()
                        .unwrap(),
                    &expected
                ));
            });
            stale_called.set(stale_called.get() + 1);
            let current_called = Rc::clone(&called);
            free(&current);
            ui.with_pane_ui(pane, |ui| {
                assert!(
                    ui.prompt_data()
                        .is_none()
                );
                assert!(ui.has_prompt());
            });
            current_called.set(current_called.get() + 1);
            assert_eq!(called.get(), 2);
        }
    }
}
