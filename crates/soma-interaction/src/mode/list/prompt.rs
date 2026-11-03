use std::cell::{Cell, RefCell};
use std::rc::Rc;

use bstr::BString;
use soma_command::command_borrow::CommandBorrow;
use soma_command::queue::executor::CommandResult;
use soma_command::queue::queues::CommandQueues;
use soma_config::options::option_owner::OptionOwner;
use soma_id::model_key::ClientKey;
use soma_id::queue_item::QueueItemId;
use soma_text::c_string::c_string_bytes;
use soma_ui::mode::list::mode_tree::{ModeTree, TreePromptSpec};
use soma_ui::mode::mode_ctx::ModeCtx;
use soma_ui::pane::prompt::prompt_option_scope;
use soma_ui::prompt::continuation::{PromptContinuation, TreePromptAction, TreePromptTarget};
use soma_ui::prompt::options::PromptOptions;
use soma_ui::prompt::prompt::Prompt;
use soma_ui::prompt::prompt_flags::PromptFlags;

use crate::mode::list::input;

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
            self.queue_accept(command, client);
        }
    }

    /// Holds the exact mode share until acceptance reaches the client's queue head or is removed.
    fn queue_accept(&self, command: CommandBorrow<'_>, client: ClientKey) {
        let tree = self
            .tree
            .clone();

        command
            .command_state()
            .tasks()
            .append(command, Some(client), b"mode_tree_prompt_accept", |cx, item| {
                Box::pin(async move {
                    cx.step(move |command, _| Self::accept(tree, command, item))
                        .await
                })
            });
    }

    /// Samples the queued item's client at execution, matching the original callback's provenance.
    fn accept(tree: ModeTree, command: CommandBorrow<'_>, item: QueueItemId) -> CommandResult {
        let client = CommandQueues::new(command)
            .item(item)
            .client_key();

        input::prompt_accept(tree, command, client);

        Ok(())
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

#[cfg(test)]
mod tests {
    use soma_command::queue::executor::Executor;
    use soma_command::queue::queues::cmdq_next;
    use soma_config::options::option_owner::OptionOwner;
    use soma_server::pane_mode;
    use soma_test_harness::local_runtime;
    use soma_ui::prompt::continuation::PromptContinuation;
    use soma_ui::prompt::prompt::PromptResult;
    use soma_ui::prompt::prompt_input::PromptFire;
    use soma_ui::prompt::prompt_kind::PromptKind;

    use super::*;
    use crate::mode::list::input::TreeInput;
    use crate::mode::list::input::tests::buffer_tree;
    use crate::prompt::dispatch;
    use crate::test_fixtures::root::clients;
    use crate::test_fixtures::{self, CommandFixture, IoFixture, mock};

    /// Observes the command's effect at actual prompt delivery, not merely after draining.
    fn observe_accept(
        command: CommandBorrow<'_>,
        client: Option<ClientKey>,
        fire: &mut PromptFire,
    ) -> PromptResult {
        let PromptContinuation::TreeSearch(target) = &fire.continuation else {
            panic!("the queued acceptance targets the installed search prompt");
        };
        assert!(
            target
                .client
                .get()
                .is_some(),
            "acceptance must use the queued item's client"
        );
        assert_eq!(
            command
                .formats()
                .options(OptionOwner::GlobalSession)
                .string(b"@before-accept"),
            b"ready"
        );

        dispatch::deliver(command, client, fire)
    }

    static EXECUTOR: Executor = Executor::new(mock::command, mock::continuation, observe_accept);

    #[test]
    fn automatic_acceptance_runs_after_preceding_client_commands_and_drops_its_tree_share() {
        let scene = PromptScene::new();

        local_runtime::run_local(|| scene.run()).unwrap();
    }

    /// Keeps the installed mode and its queue client alive while automatic acceptance is blocked.
    struct PromptScene {
        core: Rc<CommandFixture>,
        tree: ModeTree,
        client: ClientKey,
    }

    impl PromptScene {
        fn new() -> Self {
            let core = Rc::new(CommandFixture::with_executor(&EXECUTOR));
            let tree = buffer_tree(&core, &[b"first", b"second"]);
            let client = clients::register_test_client(&core, b"tree-accept");

            Self {
                core,
                tree,
                client,
            }
        }

        async fn run(self) {
            let command = self
                .core
                .command_borrow();
            let clients = command.clients();
            let mut driver = IoFixture::start(Rc::clone(&self.core)).unwrap();
            let head = test_fixtures::waiting_command(command, Some(self.client));
            clients
                .admission()
                .append(
                    Some(self.client),
                    test_fixtures::catalogue_command(
                        clients,
                        &[b"set-option", b"-g", b"@before-accept", b"ready"],
                        None,
                    ),
                );
            let share = Rc::clone(
                self.tree
                    .interaction(),
            );
            let owners = Rc::strong_count(&share);

            TreeInput::new(&self.tree).set_prompt(
                command,
                Some(self.client),
                TreePromptSpec {
                    message: b"Search? ",
                    input: b"",
                    kind: PromptKind::PROMPT_TYPE_SEARCH,
                    flags: PromptFlags::SINGLE | PromptFlags::ACCEPT,
                },
                TreePromptAction::Search,
            );
            assert_eq!(Rc::strong_count(&share), owners + 1);
            assert!(
                self.tree
                    .has_prompt()
            );
            assert_eq!(cmdq_next(command, Some(self.client), &mut driver.io_context()), 1);
            assert!(
                CommandQueues::new(command)
                    .item(head.item)
                    .is_current()
            );
            assert!(
                self.tree
                    .has_prompt(),
                "blocked acceptance must not edit the prompt"
            );

            assert!(
                !head
                    .release
                    .is_abandoned()
            );
            head.release
                .complete(());
            assert_eq!(cmdq_next(command, Some(self.client), &mut driver.io_context()), 3);

            assert!(
                !self
                    .tree
                    .has_prompt()
            );
            assert_eq!(Rc::strong_count(&share), owners);
            let state = self
                .tree
                .model()
                .borrow();
            assert_eq!(
                state
                    .search()
                    .pattern(),
                Some(
                    b"y".as_slice()
                        .into()
                )
            );
            drop(state);
            let pane = self
                .tree
                .pane_handle()
                .key()
                .unwrap();
            pane_mode::reset_pane(command.server(), pane);
        }
    }
}
