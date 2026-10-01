use super::*;
use crate::ui::prompt::{PromptInputCallback, PromptOptions};
use bstr::BString;
use std::cell::Cell as ValueCell;

#[derive(Default)]
pub(crate) struct PanePromptSpec<'a> {
    pub(crate) target: Option<FindState>,
    pub(crate) message: &'a [u8],
    pub(crate) input: &'a [u8],
    pub(crate) flags: i32,
    pub(crate) kind: PromptKind,
}

pub struct PanePrompt {
    client: ValueCell<Option<ClientKey>>,
    kind: PromptKind,
}

/// Prompt operations keep pane ownership visible while callbacks re-enter the registry.
pub(crate) struct PanePrompts<'a> {
    core: &'a CoreState,
}

impl<'a> PanePrompts<'a> {
    pub(crate) fn new(core: &'a CoreState) -> Self {
        Self {
            core,
        }
    }

    fn input(&self, key: PaneKey) -> PromptInput<'a, impl FnMut(&mut dyn FnMut(&mut Prompt))> {
        let core = self.core;
        PromptInput::new(core, move |edit: &mut dyn FnMut(&mut Prompt)| {
            core.with_registry_mut(|registry| {
                if let Some(pane) = registry.pane_mut(key)
                    && let Some(prompt) = pane
                        .prompt
                        .as_deref_mut()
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
        let data = Rc::new(PanePrompt {
            client: ValueCell::new(client),
            kind: spec.kind,
        });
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
                        if let Some(pane) = registry.pane_mut(pane_key)
                            && pane
                                .prompt_data
                                .as_ref()
                                .is_some_and(|data| Rc::ptr_eq(data, &cleanup_data))
                        {
                            pane.prompt_data = None;
                        }
                    });
                }
                if let Some(on_free) = on_free {
                    on_free();
                }
            })),
        });
        let kind = options.kind;
        let prompt = prompt_create(core, options);
        let replaced = core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(pane_key)
                .expect("prompt pane disappeared");
            let replaced = pane
                .prompt
                .replace(prompt);
            pane.prompt_data = Some(data);
            pane.flags
                .insert(PaneFlags::REDRAW);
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
                    .prompt
                    .as_deref_mut()?;
                let target = prompt.update_target();
                prompt.set_message(message);
                Some(target)
            });
        let Some((target, no_format)) = target else { return };
        let input = crate::ui::prompt::prompt_update_input(self.core, &target, no_format, input);
        self.core
            .with_registry_mut(|registry| {
                if let Some(pane) = registry.pane_mut(key)
                    && let Some(prompt) = pane
                        .prompt
                        .as_deref_mut()
                {
                    prompt.update_input(
                        self.core
                            .utf8(),
                        &input,
                    );
                    pane.flags
                        .insert(PaneFlags::REDRAW);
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
                mouse.button & MOUSE_MASK_BUTTONS as u32 == MOUSE_BUTTON_1 as u32
                    && mouse.button & MOUSE_MASK_DRAG as u32 == 0
            });
        let snapshot = self
            .core
            .with_registry(|registry| {
                let pane = registry.pane(pane_key)?;
                let prompt = pane
                    .prompt
                    .as_deref()?;
                if let Some(data) = pane
                    .prompt_data
                    .as_ref()
                {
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
                                .flags
                                .intersects(
                                    crate::app::server_client::ClientFlags::STATUS_OFF
                                        | crate::app::server_client::ClientFlags::CONTROL,
                                )
                                && client
                                    .session_key()
                                    .and_then(|key| registry.session(key))
                                    .is_some_and(|session| session.statusat == 0)
                        });
                Some((prompt.identity(), position, pane.sx, pane.sy, top))
            });
        let Some((identity, position, width, height, top)) = snapshot else {
            return PromptKeyResult::PROMPT_KEY_NOT_HANDLED;
        };
        let mut redraw = 0;
        let result = if key.is_mouse() {
            match (mouse, position) {
                (Some(mouse), Some((x, y)))
                    if mouse.button & MOUSE_MASK_BUTTONS as u32 == MOUSE_BUTTON_1 as u32
                        && mouse.button & MOUSE_MASK_DRAG as u32 == 0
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
                    .prompt
                    .as_ref()
                    .is_some_and(|prompt| prompt.has_identity(&identity));
                if same
                    && let Some(data) = pane
                        .prompt_data
                        .as_ref()
                {
                    data.client
                        .set(None);
                }
                if redraw != 0 || !same {
                    pane.flags
                        .insert(PaneFlags::REDRAW);
                }
                Some(
                    same && (result == PromptKeyResult::PROMPT_KEY_CLOSE
                        || pane
                            .prompt
                            .as_ref()
                            .is_some_and(|prompt| prompt_closed(prompt))),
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
        let pane = registry.pane_mut(key)?;
        let prompt = pane
            .prompt
            .take()?;
        let kind = match pane
            .prompt_data
            .as_ref()
        {
            Some(data) => data.kind,
            None => PromptKind::PROMPT_TYPE_INVALID,
        };
        pane.prompt_data = None;
        Some((prompt, kind))
    });
    let Some((prompt, kind)) = prompt else { return };
    drop(prompt);
    let notify = core.with_registry_mut(|registry| {
        let pane = registry.pane_mut(key)?;
        pane.flags
            .insert(PaneFlags::REDRAW);
        Some(
            !pane
                .flags
                .contains(PaneFlags::DESTROYED),
        )
    });
    if notify == Some(true) {
        window_fire_pane_prompt(core, PanePromptNotification::Closed, key, kind);
    }
}

pub fn window_pane_has_prompt(pane: &Pane) -> bool {
    pane.prompt
        .is_some()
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
            let core = crate::app::core::test_core();
            let pane = core.with_registry_mut(|registry| {
                let mut pane = Box::new(Pane::empty());
                pane.model = Some(core.handle());
                PaneRecordsMut::new(registry).create_pane(pane)
            });

            // When
            let prompts = PanePrompts::new(&core);
            prompts.update(pane, b"new", b"");
            let result = prompts.key(pane, None, Key::from_char('x'), None);

            // Then
            assert_eq!(result.0, PromptKeyResult::PROMPT_KEY_NOT_HANDLED.0);
            core.with_registry(|registry| {
                let pane = registry
                    .pane(pane)
                    .unwrap();
                assert!(
                    pane.prompt
                        .is_none(),
                    "an update must not install a missing prompt"
                );
                assert!(
                    !pane
                        .flags
                        .contains(PaneFlags::REDRAW),
                    "ignored input must not request redraw"
                );
            });
        }

        /// Given a prompt, when a mouse key lacks an event, then the prompt remains installed.
        #[test]
        fn a_mouse_key_without_an_event_is_not_handled() {
            // Given
            let core = crate::app::core::test_core();
            let pane = core.with_registry_mut(|registry| {
                let mut pane = Box::new(Pane::empty());
                pane.model = Some(core.handle());
                PaneRecordsMut::new(registry).create_pane(pane)
            });
            let prompt = prompt_create(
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
                registry
                    .pane_mut(pane)
                    .unwrap()
                    .prompt = Some(prompt)
            });

            // When
            let result = PanePrompts::new(&core).key(pane, None, Key::MOUSE, None);

            // Then
            assert_eq!(result.0, PromptKeyResult::PROMPT_KEY_NOT_HANDLED.0);
            assert!(
                core.with_registry(|registry| registry
                    .pane(pane)
                    .unwrap()
                    .prompt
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
            let core = crate::app::core::test_core();
            let pane = core.with_registry_mut(|registry| {
                let mut window = Box::new(window_empty());
                window.model = Some(core.handle());
                window
                    .layout
                    .model = Some(core.handle());
                let window = WindowRegistryMut::new(registry).create_window(window);
                registry
                    .pin_window(window)
                    .unwrap();
                let mut pane = Box::new(Pane::empty());
                pane.model = Some(core.handle());
                pane.window = Some(window);
                let pane = PaneRecordsMut::new(registry).create_pane(pane);
                registry
                    .window_mut(window)
                    .unwrap()
                    .panes
                    .push(pane);
                pane
            });
            let freed = Rc::new(Flag::new(false));
            let on_free = Rc::clone(&freed);
            let prompt = prompt_create(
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
                registry
                    .pane_mut(pane)
                    .unwrap()
                    .prompt = Some(prompt)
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
                                    .prompt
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
