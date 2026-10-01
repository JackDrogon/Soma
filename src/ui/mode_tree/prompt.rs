use super::*;
use crate::ui::prompt::PromptOptions;

/// Prompt installation and delayed acceptance for one tree facade.
pub(super) struct TreePrompt<'a> {
    tree: &'a ModeTree,
}

#[cfg(test)]
mod tests {
    use super::*;

    mod clearing {
        use super::*;

        /// Given an owned tree prompt, when cleared, then its release callback sees an empty prompt slot.
        #[test]
        fn release_callbacks_can_reenter_the_cleared_tree() {
            // Given
            let core = crate::app::core::test_core();
            let tree = super::super::super::test_support::tree();
            let released = Rc::new(StdCell::new(false));
            let callback_tree = tree.clone();
            let callback_released = Rc::clone(&released);
            let prompt = prompt_create(
                &core,
                PromptOptions {
                    callbacks: Some(PromptCallbacks {
                        input: None,
                        on_free: Some(Box::new(move || {
                            assert!(!callback_tree.has_prompt(), "prompt slot must be cleared before release");
                            callback_released.set(true);
                        })),
                    }),
                    ..PromptOptions::default()
                },
            );
            {
                let mut state = tree
                    .0
                    .borrow_mut();
                state.prompt = Some(Rc::new(RefCell::new(*prompt)));
                state
                    .screen
                    .borrow_mut()
                    .mode
                    .insert(ScreenMode::CURSOR);
            }
            // When
            tree.clear_prompt();
            // Then
            assert!(released.get(), "release callback was not called");
            assert!(
                !tree
                    .0
                    .borrow()
                    .screen
                    .borrow()
                    .mode
                    .contains(ScreenMode::CURSOR)
            );
            tree.clear_prompt();
        }
    }
}

impl<'a> TreePrompt<'a> {
    pub(super) fn new(tree: &'a ModeTree) -> Self {
        Self {
            tree,
        }
    }
    pub fn clear_prompt(&self) {
        let prompt = {
            let mut state = self
                .tree
                .0
                .borrow_mut();
            if state
                .prompt
                .is_none()
            {
                return;
            }
            state.prompt_client = None;
            state
                .prompt
                .take()
        };
        drop(prompt);
        self.tree
            .screen()
            .borrow_mut()
            .mode
            .remove(ScreenMode::CURSOR);
    }
    pub(super) fn prompt_accept(
        tree: ModeTree,
        item: QueueItemId,
        io: &mut crate::app::driver::IoContext<'_>,
    ) -> CmdResult {
        let client = io
            .core()
            .command_queues()
            .item(item)
            .client_key();
        let mut key = Key::from_char('y');
        if tree.has_prompt() && client.is_some() {
            tree.handle_key(io.core(), client, &mut key, None, None, None);
        }
        Ok(CmdFlow::Normal)
    }

    /// Installs a prompt whose callbacks stop routing once this tree mode is gone.
    pub fn set_prompt(
        &self,
        core: &crate::app::core::CoreState,
        client: Option<crate::mux::model::ClientKey>,
        prompt: &[u8],
        input: &[u8],
        prompt_type: PromptKind,
        flags: i32,
        mut input_callback: ModeTreePromptCallback,
    ) {
        let session = core.with_registry(|registry| {
            client.and_then(|key| {
                registry
                    .client(key)?
                    .session_key()
            })
        });
        let owner = match session {
            Some(session) => OptionOwner::Session(session),
            None => OptionOwner::GlobalSession,
        };
        let prompt_top = option_number(core, owner, b"status-position") == 0;
        self.tree
            .clear_prompt();
        self.tree
            .0
            .borrow_mut()
            .prompt_top = i32::from(prompt_top);
        let weak_tree = self
            .tree
            .downgrade();
        let prompt_client = Rc::new(StdCell::new(client));
        let callback_client = Rc::clone(&prompt_client);
        let callbacks = PromptCallbacks {
            input: Some(Box::new(move |core, input, key| {
                let Some(tree) = weak_tree.upgrade() else {
                    return PromptResult::PROMPT_CLOSE;
                };
                let client = callback_client.get();
                tree.with_mode(core, |context, _| input_callback(context, &tree, client, input, key))
                    .unwrap_or(PromptResult::PROMPT_CLOSE)
            })),
            on_free: None,
        };
        let options = PromptOptions {
            prompt: BString::from(c_string_bytes(prompt)),
            input: BString::from(c_string_bytes(input)),
            kind: prompt_type,
            flags: flags | PROMPT_ISMODE,
            callbacks: Some(callbacks),
            ..PromptOptions::from_options(core, owner)
        };
        let prompt = prompt_create(core, options);
        {
            let mut state = self
                .tree
                .0
                .borrow_mut();
            state.prompt = Some(Rc::new(RefCell::new(*prompt)));
            state.prompt_client = Some(prompt_client);
        }
        let pane = self
            .tree
            .pane_handle()
            .key()
            .expect("prompt tree pane");
        self.tree
            .draw(core);
        core.with_registry_mut(|registry| {
            if let Some(pane) = registry.pane_mut(pane) {
                pane.flags
                    .insert(crate::mux::window::PaneFlags::REDRAW);
            }
        });
        if flags & PROMPT_SINGLE != 0 && flags & PROMPT_ACCEPT != 0 && client.is_some() {
            let tree = self
                .tree
                .clone();
            let callback = QueueItemBatch::callback(b"mode_tree_prompt_accept", move |item, io| {
                TreePrompt::prompt_accept(tree, item, io)
            });
            core.command_queues()
                .append(client, callback);
        }
    }
}
