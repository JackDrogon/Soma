use crate::config::options::OptionOwner;
use crate::format::FormatBorrow;
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::key::Key;
use crate::kernel::model_key::{ClientKey, PaneKey};
use crate::kernel::mouse::{MouseEvent, mouse_button};
use crate::kernel::target::ResolvedTarget;
use crate::ui::UiBorrow;
use crate::ui::prompt::{
    Prompt, PromptBorrow, PromptContinuation, PromptFire, PromptFlags, PromptIdentity, PromptInput,
    PromptKeyAction, PromptKeyResult, PromptKind, options::PromptOptions,
};
use bstr::BString;
use std::cell::Cell as ValueCell;
use std::rc::Rc;

/// Borrowed creation inputs for a pane-owned prompt; installation copies message and input bytes.
/// The optional target is an owned command-target snapshot, not a model lifetime pin.
#[derive(Default)]
pub struct PanePromptSpec<'a> {
    pub target: Option<ResolvedTarget>,
    pub message: &'a [u8],
    pub input: &'a [u8],
    pub flags: PromptFlags,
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
    pub result: PromptKeyResult,
    pub close: bool,
}

impl PaneKeyOutcome {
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
        waiting_item: Option<crate::kernel::queue_item::QueueItemId>,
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
        options.client = crate::ui::prompt::continuation::PromptClient::Pane {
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
        let input = crate::ui::prompt::prompt_update_input(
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::core::test_support::test_core;
    use crate::app::test_support::inert_prompt_continuation;
    use crate::client::test_support::{
        register_test_client_with_flags, register_test_client_with_flags_and_session, session,
    };
    use crate::command::prompt::command::set_pane_prompt;
    use crate::command::prompt::dispatch;
    use crate::mux::window::{Pane, PaneFlags, PaneRecordsMut, WindowRegistryMut, test_support};
    use crate::server::pane_prompt::clear_prompt;
    use crate::ui::prompt::PromptContinuation;
    use crate::ui::prompt::continuation::probe::{self as prompt_probe, PromptProbe};
    use std::cell::Cell as Flag;

    #[test]
    fn live_projection_preserves_dead_and_absent_client_semantics() {
        let core = test_core();
        let clients = core.client_borrow();
        let client = register_test_client_with_flags(&core, b"dead", ClientFlags::DEAD);
        assert!(clients.with_clients(|clients| {
            clients
                .client(client)
                .is_some()
        }));
        assert_eq!(prompt_option_scope(core.format_borrow(), Some(client)), OptionOwner::GlobalSession);
        assert!(!prompt_row_is_top(core.format_borrow(), Some(client)));
        let removed = clients.with_clients_mut(|clients| {
            assert!(clients.detach_client(client));
            assert_eq!(clients.unpin_client(client), Ok(0));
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
        assert!(!prompt_row_is_top(core.format_borrow(), Some(client)));
        assert!(!prompt_row_is_top(core.format_borrow(), None));
    }

    #[test]
    fn prompt_row_projection_reads_current_flags_and_session_geometry() {
        let core = test_core();
        let session = session(&core, b"prompt");
        let client =
            register_test_client_with_flags_and_session(&core, b"prompt", ClientFlags::empty(), Some(session));
        assert_eq!(prompt_option_scope(core.format_borrow(), Some(client)), OptionOwner::Session(session));
        for (flags, at, expected) in [
            (ClientFlags::empty(), 0, true),
            (ClientFlags::empty(), 1, false),
            (ClientFlags::STATUS_OFF, 0, false),
            (ClientFlags::CONTROL, 0, false),
            (ClientFlags::DEAD, 0, true),
        ] {
            core.client_borrow()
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
            assert_eq!(prompt_row_is_top(core.format_borrow(), Some(client)), expected);
        }
    }

    mod admission {
        use super::*;
        use crate::kernel::geometry::Size;

        /// Given a pane without a prompt, when input or an update arrives, then neither creates one.
        #[test]
        fn an_absent_prompt_ignores_keys_and_updates() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let ui = core.ui_borrow();
            let pane = test_support::pane(&core, Size::default());

            // When
            let prompts = PanePrompts::new(ui, ui.prompt());
            prompts.update(pane, b"new", b"");
            let result = dispatch::pane_key(core.command_borrow(), pane, None, Key::from_char('x'), None);

            // Then
            assert!(result.result == PromptKeyResult::PROMPT_KEY_NOT_HANDLED);
            assert!(!result.close);
            ui.with_pane_ui(pane, |ui| {
                assert!(
                    ui.prompt()
                        .is_none(),
                    "an update must not install a missing prompt"
                );
            });
            core.mux_borrow()
                .with_registry(|registry| {
                    let pane = registry
                        .pane(pane)
                        .unwrap();
                    assert!(
                        !core
                            .mux_borrow()
                            .screens()
                            .pane_redraw_pending(pane.model_key()),
                        "ignored input must not request redraw"
                    );
                });
        }

        /// Given a prompt, when a mouse key lacks an event, then the prompt remains installed.
        #[test]
        fn a_mouse_key_without_an_event_is_not_handled() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let ui = core.ui_borrow();
            let pane = test_support::pane(&core, Size::default());
            let prompt = Prompt::new(
                ui.prompt(),
                PromptOptions {
                    continuation: Some(inert_prompt_continuation()),
                    ..Default::default()
                },
            );
            ui.with_pane_ui_mut(pane, |ui| {
                let data = Rc::new(PanePrompt::new(None, PromptKind::PROMPT_TYPE_INVALID));
                ui.install_prompt(prompt, data)
            });

            // When
            let result = dispatch::pane_key(core.command_borrow(), pane, None, Key::MOUSE, None);

            // Then
            assert!(result.result == PromptKeyResult::PROMPT_KEY_NOT_HANDLED);
            assert!(!result.close);
            assert!(
                ui.with_pane_ui(pane, |ui| ui.has_prompt())
                    .unwrap(),
                "invalid mouse input must keep the prompt"
            );
        }
    }

    mod teardown {
        use super::*;
        use crate::app::core::CoreState;
        use crate::events::{Events, probe};
        use crate::kernel::geometry::Size;
        use std::cell::RefCell;

        struct InputCapture(Rc<RefCell<Vec<&'static str>>>);

        impl Drop for InputCapture {
            fn drop(&mut self) {
                self.0
                    .borrow_mut()
                    .push("input-drop");
            }
        }

        /// Notification payloads must not become the fixture window's only lifetime pin.
        fn prompt_pane(core: &CoreState) -> PaneKey {
            let pane = test_support::pane(
                core,
                Size {
                    width: 20,
                    height: 4,
                },
            );
            core.mux_borrow()
                .with_registry_mut(|registry| {
                    let owner = registry
                        .pane(pane)
                        .unwrap();
                    let window = owner
                        .window_key()
                        .unwrap();
                    registry
                        .pin_window(window)
                        .unwrap();
                });
            pane
        }

        /// C window.c:1965–1970 publishes pane metadata, then runs incremental input before the opened notice.
        #[test]
        fn incremental_input_precedes_the_opened_notice_and_set_return() {
            let core = crate::app::core::test_support::test_core();
            crate::command::test_support::initialize_options(&core);
            let pane = prompt_pane(&core);
            let trace = Rc::new(RefCell::new(Vec::new()));
            let input_trace = Rc::clone(&trace);
            let notice_trace = Rc::clone(&trace);
            let sink = Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .add_sink(
                b"pane-prompt-opened",
                probe::sink(move |_| {
                    assert_eq!(*notice_trace.borrow(), ["input"]);
                    notice_trace
                        .borrow_mut()
                        .push("opened");
                }),
            );
            set_pane_prompt(
                core.command_borrow(),
                pane,
                None,
                PanePromptSpec {
                    input: b"initial",
                    flags: PromptFlags::INCREMENTAL,
                    ..Default::default()
                },
                prompt_probe::input(move |command, client, input, key| {
                    assert_eq!(client, None);
                    assert_eq!(input, Some(b"=".as_slice()));
                    assert!(key == PromptKeyResult::PROMPT_KEY_HANDLED);
                    command
                        .ui()
                        .with_pane_ui_mut(pane, |ui| {
                            assert!(ui.has_prompt());
                            assert!(
                                ui.prompt_data()
                                    .is_some()
                            );
                        });
                    input_trace
                        .borrow_mut()
                        .push("input");
                    crate::ui::prompt::PromptResult::PROMPT_CONTINUE
                }),
                None,
            );
            trace
                .borrow_mut()
                .push("returned");
            assert_eq!(*trace.borrow(), ["input", "opened", "returned"]);
            Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .remove_sink(sink);
            clear_prompt(core.server_borrow(), pane);
        }

        /// Replacement closes the old kind before incremental input and the new kind's opened notice.
        #[test]
        fn replacement_closes_the_old_kind_before_incremental_input_and_opened() {
            let core = crate::app::core::test_support::test_core();
            let events = core.events_borrow();
            crate::command::test_support::initialize_options(&core);
            let pane = prompt_pane(&core);
            set_pane_prompt(
                core.command_borrow(),
                pane,
                None,
                PanePromptSpec {
                    kind: PromptKind::PROMPT_TYPE_COMMAND,
                    ..Default::default()
                },
                inert_prompt_continuation(),
                None,
            );
            let trace = Rc::new(RefCell::new(Vec::new()));
            let closed_trace = Rc::clone(&trace);
            let closed = Events::new(events.dispatch()).add_sink(
                b"pane-prompt-closed",
                probe::sink(move |context| {
                    assert_eq!(
                        context
                            .data()
                            .get(b"prompt_type"),
                        Some(bstr::BStr::new(b"command"))
                    );
                    closed_trace
                        .borrow_mut()
                        .push("closed-command");
                }),
            );
            let opened_trace = Rc::clone(&trace);
            let opened = Events::new(events.dispatch()).add_sink(
                b"pane-prompt-opened",
                probe::sink(move |context| {
                    assert_eq!(
                        context
                            .data()
                            .get(b"prompt_type"),
                        Some(bstr::BStr::new(b"search"))
                    );
                    opened_trace
                        .borrow_mut()
                        .push("opened-search");
                }),
            );
            let input_trace = Rc::clone(&trace);
            set_pane_prompt(
                core.command_borrow(),
                pane,
                None,
                PanePromptSpec {
                    kind: PromptKind::PROMPT_TYPE_SEARCH,
                    flags: PromptFlags::INCREMENTAL,
                    ..Default::default()
                },
                prompt_probe::input(move |_, _, _, _| {
                    input_trace
                        .borrow_mut()
                        .push("incremental");
                    crate::ui::prompt::PromptResult::PROMPT_CONTINUE
                }),
                None,
            );
            assert_eq!(*trace.borrow(), ["closed-command", "incremental", "opened-search"]);
            Events::new(events.dispatch()).remove_sink(closed);
            Events::new(events.dispatch()).remove_sink(opened);
            clear_prompt(core.server_borrow(), pane);
        }

        /// C samples the opening session before free can remove the client; its vi options still apply.
        #[test]
        fn opening_scope_is_sampled_before_cleanup_removes_the_client() {
            use crate::client::test_support::{register_test_client_with_session, session};

            let core = crate::app::core::test_support::test_core();
            crate::command::test_support::initialize_options(&core);
            let pane = prompt_pane(&core);
            let session = session(&core, b"opening-scope");
            core.mux_borrow()
                .with_registry_mut(|models| {
                    let session = models
                        .session_mut(session)
                        .unwrap();
                    session
                        .options_mut()
                        .set_number(b"status-keys", 1);
                });
            let globals = core
                .mux_borrow()
                .globals();
            globals
                .global_session_options()
                .borrow_mut()
                .set_number(b"status-keys", 0);
            let client = register_test_client_with_session(&core, b"opening-scope", session);
            let weak_core = std::sync::Arc::downgrade(&core.shared_state());
            set_pane_prompt(
                core.command_borrow(),
                pane,
                None,
                PanePromptSpec::default(),
                PromptContinuation::Probe(PromptProbe::new(
                    Box::new(|_, _, _, _| crate::ui::prompt::PromptResult::PROMPT_CONTINUE),
                    Some(Box::new(move || {
                        let core = weak_core
                            .upgrade()
                            .unwrap();
                        let removed = core
                            .client_borrow()
                            .with_clients_mut(|clients| {
                                assert!(clients.detach_client(client));
                                assert_eq!(clients.unpin_client(client), Ok(0));
                                clients
                                    .remove_client(client)
                                    .unwrap()
                            });
                        drop(removed);
                    })),
                )),
                None,
            );
            set_pane_prompt(
                core.command_borrow(),
                pane,
                Some(client),
                PanePromptSpec::default(),
                prompt_probe::input(|_, _, _, _| panic!("vi Escape must switch mode without invoking input")),
                None,
            );
            assert!(
                core.client_borrow()
                    .with_clients(|clients| {
                        clients
                            .client(client)
                            .is_none()
                    })
            );
            let result = dispatch::pane_key(core.command_borrow(), pane, None, Key::from_char('\u{1b}'), None);
            assert!(result.result == PromptKeyResult::PROMPT_KEY_HANDLED);
            assert!(!result.close);
            assert_eq!(
                core.ui_borrow()
                    .with_pane_ui(pane, |ui| ui.has_prompt()),
                Some(true)
            );
            clear_prompt(core.server_borrow(), pane);
        }

        /// C window.c window_pane_clear_prompt() marks redraw before the closed notice and skips destroyed panes.
        #[test]
        fn the_closed_notice_follows_redraw_and_skips_destroyed_panes() {
            use crate::emulator::pane_screens::ScreenFlags;

            let core = crate::app::core::test_support::test_core();
            let mux = core.mux_borrow();
            crate::command::test_support::initialize_options(&core);
            let pane = prompt_pane(&core);
            let closed = Rc::new(ValueCell::new(0));
            let notices = Rc::clone(&closed);
            let sink = Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .add_sink(
                b"pane-prompt-closed",
                probe::sink(move |context| {
                    let mux = context
                        .server()
                        .mux();
                    let screens = mux.screens();
                    assert!(screens.pane_redraw_pending(pane), "redraw is requested before the notice");
                    notices.set(notices.get() + 1);
                }),
            );
            let open = || {
                set_pane_prompt(
                    core.command_borrow(),
                    pane,
                    None,
                    PanePromptSpec::default(),
                    inert_prompt_continuation(),
                    None,
                );
                mux.screens()
                    .remove_flags(pane, ScreenFlags::REDRAW);
            };

            open();
            clear_prompt(core.server_borrow(), pane);
            assert_eq!(closed.get(), 1);

            open();
            mux.with_registry_mut(|registry| {
                registry
                    .pane_mut(pane)
                    .unwrap()
                    .insert_flags(PaneFlags::DESTROYED);
            });
            clear_prompt(core.server_borrow(), pane);
            assert_eq!(closed.get(), 1, "a destroyed pane must not publish the closed notice");
            assert!(
                mux.screens()
                    .pane_redraw_pending(pane),
                "a destroyed pane still requests redraw"
            );
            Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .remove_sink(sink);
        }

        #[test]
        fn on_free_can_reenter_set_before_the_input_capture_is_dropped() {
            let core = crate::app::core::test_support::test_core();
            crate::command::test_support::initialize_options(&core);
            let pane = prompt_pane(&core);
            let trace = Rc::new(RefCell::new(Vec::new()));
            let capture = InputCapture(Rc::clone(&trace));
            let free_trace = Rc::clone(&trace);
            let weak_core = std::sync::Arc::downgrade(&core.shared_state());
            set_pane_prompt(
                core.command_borrow(),
                pane,
                None,
                PanePromptSpec::default(),
                PromptContinuation::Probe(PromptProbe::new(
                    Box::new(move |_, _, _, _| {
                        let _ = &capture;
                        crate::ui::prompt::PromptResult::PROMPT_CONTINUE
                    }),
                    Some(Box::new(move || {
                        let root = weak_core
                            .upgrade()
                            .unwrap();
                        let core = root.as_ref();
                        core.ui_borrow()
                            .with_pane_ui(pane, |ui| {
                                assert!(!ui.has_prompt());
                                assert!(
                                    ui.prompt_data()
                                        .is_none()
                                );
                            });
                        free_trace
                            .borrow_mut()
                            .push("free");
                        set_pane_prompt(
                            core.command_borrow(),
                            pane,
                            None,
                            PanePromptSpec {
                                message: b"replacement",
                                ..Default::default()
                            },
                            inert_prompt_continuation(),
                            None,
                        );
                        free_trace
                            .borrow_mut()
                            .push("reentered");
                    })),
                )),
                None,
            );
            clear_prompt(core.server_borrow(), pane);
            assert_eq!(*trace.borrow(), ["free", "reentered", "input-drop"]);
            core.ui_borrow()
                .with_pane_ui(pane, |ui| {
                    assert!(ui.has_prompt());
                    assert!(
                        ui.prompt_data()
                            .is_some()
                    );
                });
            clear_prompt(core.server_borrow(), pane);
        }

        #[test]
        fn closing_input_does_not_clear_a_reentrant_replacement_or_its_client() {
            use crate::client::test_support::register_test_client;
            use crate::ui::prompt::PromptResult;

            let core = crate::app::core::test_support::test_core();
            crate::command::test_support::initialize_options(&core);
            let pane = prompt_pane(&core);
            let client = register_test_client(&core, b"prompt");
            set_pane_prompt(
                core.command_borrow(),
                pane,
                None,
                PanePromptSpec {
                    flags: PromptFlags::SINGLE,
                    ..Default::default()
                },
                prompt_probe::input(move |command, input_client, input, _| {
                    assert_eq!(input_client, Some(client));
                    assert_eq!(input, Some(b"x".as_slice()));
                    set_pane_prompt(
                        command,
                        pane,
                        Some(client),
                        PanePromptSpec::default(),
                        inert_prompt_continuation(),
                        None,
                    );
                    PromptResult::PROMPT_CLOSE
                }),
                None,
            );
            let result =
                dispatch::pane_key(core.command_borrow(), pane, Some(client), Key::from_char('x'), None);
            assert!(result.result == PromptKeyResult::PROMPT_KEY_CLOSE);
            assert!(!result.close, "a reentrant replacement is not eligible for clearing");
            core.ui_borrow()
                .with_pane_ui(pane, |ui| {
                    assert!(ui.has_prompt());
                    assert_eq!(
                        ui.prompt_data()
                            .unwrap()
                            .client
                            .get(),
                        Some(client)
                    );
                });
            clear_prompt(core.server_borrow(), pane);
        }

        /// Free forgets the pane's metadata only while it still names this prompt, then runs the caller's free.
        #[test]
        fn free_only_forgets_matching_metadata_before_next() {
            let core = crate::app::core::test_support::test_core();
            let ui = core.ui_borrow();
            let pane = test_support::pane(&core, Size::default());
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
                        client: crate::ui::prompt::continuation::PromptClient::Pane {
                            pane,
                            data: Rc::clone(identity),
                        },
                        ..Default::default()
                    },
                );
                prompt
                    .free()
                    .release(
                        core.client_borrow()
                            .queue(),
                        core.client_borrow()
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

        /// Given a pane prompt, when cleared, then its owner is removed and freed before the close event.
        #[test]
        fn the_free_callback_precedes_the_reentrant_close_notification() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let ui = core.ui_borrow();
            let pane = core
                .mux_borrow()
                .with_registry_and_screens_mut(|registry, records| {
                    let window = Box::new(test_support::window(&core, Size::default()));
                    let window = WindowRegistryMut::new(registry).create_window(window);
                    registry
                        .pin_window(window)
                        .unwrap();
                    let settings = crate::mux::emulator_settings::default_emulator_settings().window_defaults;
                    let (pane, screens, _, _) = Pane::new(core.mux_borrow(), window, 0, 0, settings);
                    let pane = PaneRecordsMut::new(registry).create_pane(Box::new(pane));
                    records
                        .register(pane, screens)
                        .unwrap();
                    registry
                        .window_mut(window)
                        .unwrap()
                        .insert_pane_at(0, 0, pane);
                    pane
                });
            ui.panes()
                .register(pane);
            let freed = Rc::new(Flag::new(false));
            let on_free = Rc::clone(&freed);
            let prompt = Prompt::new(
                ui.prompt(),
                PromptOptions {
                    continuation: Some(PromptContinuation::Probe(PromptProbe::new(
                        Box::new(|_, _, _, _| crate::ui::prompt::PromptResult::PROMPT_CONTINUE),
                        Some(Box::new(move || on_free.set(true))),
                    ))),
                    ..Default::default()
                },
            );
            ui.with_pane_ui_mut(pane, |ui| {
                let data = Rc::new(PanePrompt::new(None, PromptKind::PROMPT_TYPE_INVALID));
                ui.install_prompt(prompt, data)
            });
            let seen = Rc::new(Flag::new(false));
            let notified = Rc::clone(&seen);
            let sink = Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .add_sink(
                b"pane-prompt-closed",
                probe::sink(move |context| {
                    assert!(freed.get(), "the prompt must be freed before its close notification");
                    let server = context.server();
                    server
                        .ui()
                        .with_pane_ui(pane, |ui| {
                            assert!(!ui.has_prompt(), "the prompt owner has been removed");
                        });
                    notified.set(true);
                }),
            );

            // When
            clear_prompt(core.server_borrow(), pane);

            // Then
            assert!(seen.get(), "one close notification must reach the reentrant sink");
            Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .remove_sink(sink);
        }
    }
}
