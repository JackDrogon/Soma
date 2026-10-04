use super::*;
use crate::terminal::tty_keys::mouse_button;
use crate::ui::prompt::{PromptFlags, PromptInputCallback, PromptOptions};
use bstr::BString;
use std::cell::Cell as ValueCell;

#[derive(Default)]
pub(crate) struct PanePromptSpec<'a> {
    pub(crate) target: Option<FindState>,
    pub(crate) message: &'a [u8],
    pub(crate) input: &'a [u8],
    pub(crate) flags: PromptFlags,
    pub(crate) kind: PromptKind,
}

pub struct PanePrompt {
    client: ValueCell<Option<ClientKey>>,
    kind: PromptKind,
}

impl PanePrompt {
    pub(crate) fn new(client: Option<ClientKey>, kind: PromptKind) -> Self {
        Self {
            client: ValueCell::new(client),
            kind,
        }
    }
}

/// Prompt operations keep pane ownership visible while callbacks re-enter the registry.
pub(crate) struct PanePrompts<'a> {
    core: &'a CoreState,
}

type PromptEdit<'a> = &'a mut (dyn FnMut(&mut Prompt) + 'a);

impl<'a> PanePrompts<'a> {
    pub(crate) fn new(core: &'a CoreState) -> Self {
        Self {
            core,
        }
    }

    fn input(&self, key: PaneKey) -> PromptInput<'a, impl FnMut(PromptEdit<'_>)> {
        let core = self.core;
        PromptInput::new(core, move |edit: PromptEdit<'_>| {
            core.with_registry_mut(|registry| {
                if let Some(pane) = registry.pane_mut(key)
                    && let Some(prompt) = pane.prompt_mut()
                {
                    edit(prompt);
                }
            });
        })
    }

    pub(crate) fn set(
        &self,
        pane_key: PaneKey,
        client: Option<ClientKey>,
        spec: PanePromptSpec<'_>,
        mut input_callback: PromptInputCallback,
        on_free: Option<Box<dyn FnOnce()>>,
    ) {
        let core = self.core;
        let session = core.with_registry(|registry| {
            client
                .and_then(|key| registry.client(key))
                .and_then(Client::session_key)
        });
        let owner = match session {
            Some(session) => OptionOwner::Session(session),
            None => OptionOwner::GlobalSession,
        };
        window_pane_clear_prompt(core, pane_key);
        let mut options = PromptOptions {
            target: spec.target,
            prompt: BString::from(spec.message),
            input: BString::from(spec.input),
            flags: spec.flags,
            kind: spec.kind,
            ..PromptOptions::from_options(core, owner)
        };
        let data = Rc::new(PanePrompt::new(client, spec.kind));
        let input_data = Rc::clone(&data);
        let cleanup_data = Rc::clone(&data);
        let cleanup = core.cleanup_token();
        options.callbacks = Some(PromptCallbacks {
            input: Some(Box::new(move |core, input, key| {
                let client = input_data
                    .client
                    .get()
                    .filter(|&key| {
                        core.with_registry(|registry| {
                            registry
                                .client(key)
                                .is_some()
                        })
                    });
                input_callback(core, client, input, key)
            })),
            on_free: Some(Box::new(move || {
                if let Some(core) = cleanup.upgrade() {
                    core.with_registry_mut(|registry| {
                        if let Some(pane) = registry.pane_mut(pane_key) {
                            pane.forget_prompt_data(&cleanup_data);
                        }
                    });
                }
                if let Some(on_free) = on_free {
                    on_free();
                }
            })),
        });
        let kind = options.kind;
        let prompt = Prompt::new(core, options);
        let replaced = core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(pane_key)
                .expect("prompt pane disappeared");
            let replaced = pane.install_prompt(prompt, data);
            pane.insert_flags(PaneFlags::REDRAW);
            replaced
        });
        // Cleanup may have installed another prompt; its destructor must not run under the commit borrow.
        drop(replaced);
        self.input(pane_key)
            .incremental_start();
        window_fire_pane_prompt(core, PanePromptNotification::Opened, pane_key, kind);
    }

    pub(crate) fn update(&self, key: PaneKey, message: &[u8], input: &[u8]) {
        let target = self
            .core
            .with_registry_mut(|registry| {
                let prompt = registry
                    .pane_mut(key)?
                    .prompt_mut()?;
                let target = prompt.update_target();
                prompt.set_message(message);
                Some(target)
            });
        let Some((target, no_format)) = target else { return };
        let input = crate::ui::prompt::prompt_update_input(self.core, &target, no_format, input);
        self.core
            .with_registry_mut(|registry| {
                if let Some(pane) = registry.pane_mut(key)
                    && let Some(prompt) = pane.prompt_mut()
                {
                    prompt.update_input(
                        self.core
                            .utf8(),
                        &input,
                    );
                    pane.insert_flags(PaneFlags::REDRAW);
                }
            });
    }

    pub(crate) fn key(
        &self,
        pane_key: PaneKey,
        client: Option<ClientKey>,
        key: Key,
        mouse: Option<&MouseEvent>,
    ) -> PromptKeyResult {
        let mouse_valid = key.is_mouse()
            && mouse.is_some_and(|mouse| {
                mouse.button & mouse_button::BUTTON_MASK == mouse_button::LEFT
                    && mouse.button & mouse_button::DRAG == 0
            });
        let snapshot = self
            .core
            .with_registry(|registry| {
                let pane = registry.pane(pane_key)?;
                let prompt = pane.prompt()?;
                if let Some(data) = pane.prompt_data() {
                    data.client
                        .set(client);
                }
                let position = if mouse_valid {
                    mouse.and_then(|mouse| pane.mouse_position(mouse, false))
                } else {
                    None
                };
                let top = mouse_valid
                    && client
                        .and_then(|key| registry.client(key))
                        .is_some_and(|client| {
                            !client
                                .flags()
                                .intersects(
                                    crate::app::server_client::ClientFlags::STATUS_OFF
                                        | crate::app::server_client::ClientFlags::CONTROL,
                                )
                                && client
                                    .session_key()
                                    .and_then(|key| registry.session(key))
                                    .is_some_and(|session| session.status_at() == 0)
                        });
                Some((
                    prompt.identity(),
                    position,
                    pane.size()
                        .width,
                    pane.size()
                        .height,
                    top,
                ))
            });
        let Some((identity, position, width, height, top)) = snapshot else {
            return PromptKeyResult::PROMPT_KEY_NOT_HANDLED;
        };
        let mut redraw = 0;
        let result = if key.is_mouse() {
            match (mouse, position) {
                (Some(mouse), Some((x, y)))
                    if mouse.button & mouse_button::BUTTON_MASK == mouse_button::LEFT
                        && mouse.button & mouse_button::DRAG == 0
                        && y == if top { 0 } else { height - 1 } =>
                {
                    self.input(pane_key)
                        .mouse(x, 0, width, &mut redraw)
                }
                _ => PromptKeyResult::PROMPT_KEY_NOT_HANDLED,
            }
        } else {
            self.input(pane_key)
                .handle_key(key, &mut redraw)
        };
        let close = self
            .core
            .with_registry_mut(|registry| {
                let pane = registry.pane_mut(pane_key)?;
                let same = pane
                    .prompt()
                    .is_some_and(|prompt| prompt.has_identity(&identity));
                if same && let Some(data) = pane.prompt_data() {
                    data.client
                        .set(None);
                }
                if redraw != 0 || !same {
                    pane.insert_flags(PaneFlags::REDRAW);
                }
                Some(
                    same && (result == PromptKeyResult::PROMPT_KEY_CLOSE
                        || pane
                            .prompt()
                            .is_some_and(Prompt::is_closed)),
                )
            });
        if close == Some(true) {
            window_pane_clear_prompt(self.core, pane_key);
        }
        result
    }
}

pub fn window_pane_clear_prompt(core: &CoreState, key: PaneKey) {
    let prompt = core.with_registry_mut(|registry| {
        let (prompt, data) = registry
            .pane_mut(key)?
            .take_prompt()?;
        let kind = match data {
            Some(data) => data.kind,
            None => PromptKind::PROMPT_TYPE_INVALID,
        };
        Some((prompt, kind))
    });
    let Some((prompt, kind)) = prompt else { return };
    drop(prompt);
    let notify = core.with_registry_mut(|registry| {
        let pane = registry.pane_mut(key)?;
        pane.insert_flags(PaneFlags::REDRAW);
        Some(
            !pane
                .flags()
                .contains(PaneFlags::DESTROYED),
        )
    });
    if notify == Some(true) {
        window_fire_pane_prompt(core, PanePromptNotification::Closed, key, kind);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell as Flag;

    mod admission {
        use super::*;

        /// Given a pane without a prompt, when input or an update arrives, then neither creates one.
        #[test]
        fn an_absent_prompt_ignores_keys_and_updates() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let pane = test_support::pane(&core, crate::geometry::Size::default());

            // When
            let prompts = PanePrompts::new(&core);
            prompts.update(pane, b"new", b"");
            let result = prompts.key(pane, None, Key::from_char('x'), None);

            // Then
            assert!(result == PromptKeyResult::PROMPT_KEY_NOT_HANDLED);
            core.with_registry(|registry| {
                let pane = registry
                    .pane(pane)
                    .unwrap();
                assert!(
                    pane.prompt()
                        .is_none(),
                    "an update must not install a missing prompt"
                );
                assert!(
                    !pane
                        .flags()
                        .contains(PaneFlags::REDRAW),
                    "ignored input must not request redraw"
                );
            });
        }

        /// Given a prompt, when a mouse key lacks an event, then the prompt remains installed.
        #[test]
        fn a_mouse_key_without_an_event_is_not_handled() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let pane = test_support::pane(&core, crate::geometry::Size::default());
            let prompt = Prompt::new(
                &core,
                PromptOptions {
                    callbacks: Some(PromptCallbacks {
                        input: None,
                        on_free: None,
                    }),
                    ..Default::default()
                },
            );
            core.with_registry_mut(|registry| {
                let data = Rc::new(PanePrompt::new(None, PromptKind::PROMPT_TYPE_INVALID));
                registry
                    .pane_mut(pane)
                    .unwrap()
                    .install_prompt(prompt, data)
            });

            // When
            let result = PanePrompts::new(&core).key(pane, None, Key::MOUSE, None);

            // Then
            assert!(result == PromptKeyResult::PROMPT_KEY_NOT_HANDLED);
            assert!(
                core.with_registry(|registry| registry
                    .pane(pane)
                    .unwrap()
                    .prompt()
                    .is_some()),
                "invalid mouse input must keep the prompt"
            );
        }
    }

    mod teardown {
        use super::*;

        /// Given a pane prompt, when cleared, then its owner is removed and freed before the close event.
        #[test]
        fn the_free_callback_precedes_the_reentrant_close_notification() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let pane = core.with_registry_mut(|registry| {
                let window = Box::new(test_support::window(&core, crate::geometry::Size::default()));
                let window = WindowRegistryMut::new(registry).create_window(window);
                registry
                    .pin_window(window)
                    .unwrap();
                let pane = Box::new(Pane::new(&core, window, 0, 0));
                let pane = PaneRecordsMut::new(registry).create_pane(pane);
                registry
                    .window_mut(window)
                    .unwrap()
                    .insert_pane_at(0, 0, pane);
                pane
            });
            let freed = Rc::new(Flag::new(false));
            let on_free = Rc::clone(&freed);
            let prompt = Prompt::new(
                &core,
                PromptOptions {
                    callbacks: Some(PromptCallbacks {
                        input: None,
                        on_free: Some(Box::new(move || on_free.set(true))),
                    }),
                    ..Default::default()
                },
            );
            core.with_registry_mut(|registry| {
                let data = Rc::new(PanePrompt::new(None, PromptKind::PROMPT_TYPE_INVALID));
                registry
                    .pane_mut(pane)
                    .unwrap()
                    .install_prompt(prompt, data)
            });
            let seen = Rc::new(Flag::new(false));
            let notified = Rc::clone(&seen);
            let sink = core
                .events()
                .add_sink(b"pane-prompt-closed", move |context| {
                    assert!(freed.get(), "the prompt must be freed before its close notification");
                    context
                        .core()
                        .with_registry(|registry| {
                            assert!(
                                registry
                                    .pane(pane)
                                    .unwrap()
                                    .prompt()
                                    .is_none(),
                                "the prompt owner has been removed"
                            );
                        });
                    notified.set(true);
                });

            // When
            window_pane_clear_prompt(&core, pane);

            // Then
            assert!(seen.get(), "one close notification must reach the reentrant sink");
            core.events()
                .remove_sink(sink);
        }
    }
}
