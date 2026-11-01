use std::cell::{Cell, RefCell};
use std::rc::Rc;

use bstr::BString;
use soma_command::command_borrow::CommandBorrow;
use soma_command::queue::queues::CommandQueues;
use soma_config::options::option_owner::OptionOwner;
use soma_kernel::model_key::ClientKey;
use soma_text::c_string::c_string_bytes;
use soma_ui::mode::list::mode_tree::{ModeTree, TreePromptSpec};
use soma_ui::mode::mode_ctx::ModeCtx;
use soma_ui::pane::prompt::prompt_option_scope;
use soma_ui::prompt::continuation::{PromptContinuation, TreePromptAction, TreePromptTarget};
use soma_ui::prompt::options::PromptOptions;
use soma_ui::prompt::prompt::Prompt;
use soma_ui::prompt::prompt_flags::PromptFlags;

/// Installs prompt policy while UI retains the prompt's screen, storage and exact-share identity.
pub(super) struct TreePrompt<'a> {
    tree: &'a ModeTree,
}

impl<'a> TreePrompt<'a> {
    /// Borrows the existing facade without introducing another retained share.
    pub(super) fn new(tree: &'a ModeTree) -> Self {
        Self {
            tree,
        }
    }

    /// Installs a prompt before drawing, marking redraw and finally queueing optional automatic acceptance.
    pub(super) fn set_prompt(
        &self,
        command: CommandBorrow<'_>,
        context: &ModeCtx<'_>,
        client: Option<ClientKey>,
        spec: TreePromptSpec<'_>,
        action: TreePromptAction,
    ) {
        let input = context.input();
        let owner = prompt_option_scope(input.formats(), client);
        // Step 1: sample option policy before releasing the old prompt, then publish the new callback identity.
        let top = input
            .options(owner)
            .number(b"status-position")
            == 0;
        self.tree
            .clear_prompt();
        self.tree
            .model()
            .borrow_mut()
            .set_prompt_top(i32::from(top));
        let (options, prompt_client) = self.options(owner, client, &spec, action, context);
        let prompt = Prompt::new(input.prompt_borrow(), options);
        {
            let mut state = self
                .tree
                .interaction()
                .borrow_mut();
            state.set_prompt(Some(Rc::new(RefCell::new(*prompt))));
            state.set_prompt_client(Some(prompt_client));
        }
        // Step 2: draw with the installed prompt before marking its still-registered pane.
        let pane = self
            .tree
            .pane_handle()
            .key()
            .expect("prompt tree pane");
        self.tree
            .draw(command.ui());
        {
            input
                .mux()
                .assert_registry_unborrowed();
            let mut registry = input
                .mux()
                .registry()
                .borrow_mut();
            if let Some(pane) = registry.pane_mut(pane) {
                command
                    .mux()
                    .screens()
                    .mark_redraw(pane.model_key());
            }
        }
        // Step 3: the queue retains this exact share until execution or cancellation, never a replacement mode.
        if spec
            .flags
            .contains(PromptFlags::SINGLE | PromptFlags::ACCEPT)
            && let Some(client) = client
        {
            CommandQueues::new(command).queue_tree_prompt_accept(
                self.tree
                    .clone(),
                client,
            );
        }
    }

    /// Builds weak callback routing and owned text after the previous prompt's release has completed.
    fn options(
        &self,
        owner: OptionOwner,
        client: Option<ClientKey>,
        spec: &TreePromptSpec<'_>,
        action: TreePromptAction,
        context: &ModeCtx<'_>,
    ) -> (PromptOptions, Rc<Cell<Option<ClientKey>>>) {
        let tree = self
            .tree
            .downgrade();
        let prompt_client = Rc::new(Cell::new(client));
        let target = TreePromptTarget {
            tree,
            client: Rc::clone(&prompt_client),
        };
        let continuation = match action {
            TreePromptAction::Search => PromptContinuation::TreeSearch(target),
            TreePromptAction::Filter => PromptContinuation::TreeFilter(target),
            TreePromptAction::Tree(action) => PromptContinuation::TreeAction {
                target,
                action,
            },
            TreePromptAction::CustomizeConfirm(tagged) => PromptContinuation::CustomizeConfirm {
                target,
                tagged,
            },
            TreePromptAction::CustomizeEdit {
                item,
                action,
            } => PromptContinuation::CustomizeEdit {
                target,
                item,
                action,
            },
        };
        let options = PromptOptions {
            prompt: BString::from(c_string_bytes(spec.message)),
            input: BString::from(c_string_bytes(spec.input)),
            kind: spec.kind,
            flags: spec.flags | PromptFlags::IS_MODE,
            continuation: Some(continuation),
            ..PromptOptions::from_options(
                context
                    .input()
                    .formats(),
                owner,
            )
        };
        (options, prompt_client)
    }
}
