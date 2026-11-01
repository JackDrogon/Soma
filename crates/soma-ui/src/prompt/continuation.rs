use std::cell::Cell;
use std::rc::Rc;

use bstr::BString;
use soma_client::client_pins::ClientPins;
use soma_kernel::model_key::{ClientKey, PaneKey};
use soma_kernel::queue_item::QueueItemId;
use soma_language::cmd_list::CmdList;
use soma_queue::prepared_command::PreparedCommand;

use super::prompt_flags::PromptFlags;
use super::prompt_kind::PromptKind;
use crate::mode::customize::customize_item::CustomizeItem;
use crate::mode::id::ModeId;
use crate::mode::list::mode_tree::WeakModeTree;
use crate::pane::prompt::PanePrompt;

/// Client routing captured by the status and pane prompt adapters.
#[derive(Default)]
pub enum PromptClient {
    #[default]
    /// Uses the client supplied at input delivery, including clientless delivery.
    Direct,
    /// Routes input to the captured status-line client only while it remains registered.
    Status(ClientKey),
    /// Resolves input through shared pane-prompt metadata rather than a fixed client.
    Pane {
        /// Pane whose matching prompt metadata is cleared when the prompt is released.
        pane: PaneKey,
        /// Shared prompt identity and current input client, retained through in-flight delivery.
        data: Rc<PanePrompt>,
    },
}

/// Owned progress for `command-prompt`; its input policy belongs to command.
pub struct CommandPromptState {
    state: Box<PreparedCommand>,
    flags: PromptFlags,
    prompt_type: PromptKind,
    pane: Option<PaneKey>,
    prompts: Vec<CommandPromptEntry>,
    current: usize,
    argv: Vec<BString>,
}

impl CommandPromptState {
    /// Retains prepared commands and their prompt progress in declaration order.
    pub fn new(
        state: Box<PreparedCommand>,
        flags: PromptFlags,
        prompt_type: PromptKind,
        pane: Option<PaneKey>,
        prompts: Vec<CommandPromptEntry>,
        current: usize,
        argv: Vec<BString>,
    ) -> Self {
        Self {
            state,
            flags,
            prompt_type,
            pane,
            prompts,
            current,
            argv,
        }
    }

    /// Borrows the prepared command owner without transferring its retained resources.
    pub fn state(&self) -> &PreparedCommand {
        &self.state
    }

    /// Mutably borrows the prepared commands for response substitution.
    pub fn state_mut(&mut self) -> &mut PreparedCommand {
        &mut self.state
    }

    /// Returns the input policy flags used by command prompt delivery.
    pub fn flags(&self) -> PromptFlags {
        self.flags
    }

    /// Mutably borrows the policy flags for additional prompt options.
    pub fn flags_mut(&mut self) -> &mut PromptFlags {
        &mut self.flags
    }

    /// Replaces the configured input policy flags.
    pub fn set_flags(&mut self, flags: PromptFlags) {
        self.flags = flags;
    }

    /// Returns the configured prompt kind.
    pub fn prompt_type(&self) -> PromptKind {
        self.prompt_type
    }

    /// Replaces the configured prompt kind.
    pub fn set_prompt_type(&mut self, prompt_type: PromptKind) {
        self.prompt_type = prompt_type;
    }

    /// Returns the optional pane destination retained by the prompt.
    pub fn pane(&self) -> Option<PaneKey> {
        self.pane
    }

    /// Borrows the ordered prompt labels and initial inputs.
    pub fn prompts(&self) -> &Vec<CommandPromptEntry> {
        &self.prompts
    }

    /// Replaces the configured prompt labels and initial inputs.
    pub fn set_prompts(&mut self, prompts: Vec<CommandPromptEntry>) {
        self.prompts = prompts;
    }

    /// Returns the index of the prompt currently accepting input.
    pub fn current(&self) -> usize {
        self.current
    }

    /// Mutably borrows the prompt index when advancing accepted input.
    pub fn current_mut(&mut self) -> &mut usize {
        &mut self.current
    }

    /// Borrows the responses already accepted in prompt order.
    pub fn argv(&self) -> &Vec<BString> {
        &self.argv
    }

    /// Mutably borrows the accepted responses for appending input.
    pub fn argv_mut(&mut self) -> &mut Vec<BString> {
        &mut self.argv
    }
}

/// One prompt label and its optional literal initial input.
pub struct CommandPromptEntry {
    /// Initial input bytes, with `None` preserving an omitted literal input.
    pub input: Option<BString>,
    /// Label bytes for this step, including any space added during command configuration.
    pub prompt: BString,
}

/// Confirmation data; freeing it does not continue its waiting command.
pub struct ConfirmBeforeState {
    /// Foreground command to resume after either confirmation or cancellation; absent for background prompts.
    pub item: Option<QueueItemId>,
    /// Prepared command list enqueued only when the captured client confirms.
    pub cmdlist: Rc<CmdList>,
    /// First input byte that counts as an affirmative response.
    pub confirm_key: u8,
    /// Whether a carriage return also counts as confirmation.
    pub default_yes: bool,
}

/// Exact weak tree identity and the transient client selected by tree input.
pub struct TreePromptTarget {
    /// Weak identity of the exact tree instance, preventing delivery to a replacement mode.
    pub tree: WeakModeTree,
    /// Input-client slot shared with the tree and updated before prompt delivery.
    pub client: Rc<Cell<Option<ClientKey>>>,
}

/// The choose-tree action selected when its prompt is opened.
#[derive(Clone, Copy)]
pub enum WindowTreePromptAction {
    /// Runs the entered command against the tree's selected or tagged targets.
    Command,
    /// Confirms destruction of the currently selected pane, window or session.
    KillCurrent,
    /// Confirms destruction of the tree's tagged targets.
    KillTagged,
}

/// The customize edit selected when its row snapshot is captured.
#[derive(Clone, Copy)]
pub enum CustomizePromptAction {
    /// Replaces the captured environment variable's value.
    SetEnvironment,
    /// Creates a user option or hook in the captured scope.
    AddOption,
    /// Creates an environment variable in the captured scope.
    AddEnvironment,
    /// Replaces the captured option or array element's value.
    SetOption,
    /// Moves an array element to the entered, previously unused key.
    SetArrayKey,
    /// Replaces the command list bound to the captured key.
    SetCommand,
    /// Replaces the descriptive note on the captured key binding.
    SetNote,
    /// Creates a binding for the entered key in the captured key table.
    AddKey,
}

/// A tree prompt's policy before its weak routing identity is installed.
pub enum TreePromptAction {
    /// Searches tree rows using incremental prompt input.
    Search,
    /// Replaces the expression used to filter tree rows.
    Filter,
    /// Selects command execution or kill confirmation for a choose-tree prompt.
    Tree(WindowTreePromptAction),
    /// Confirms a customize change; `true` applies it to tagged rows rather than the current row.
    CustomizeConfirm(bool),
    /// Edits a captured customize row without borrowing its installed mode state.
    CustomizeEdit {
        /// Row snapshot retaining the resource and scope to revalidate before mutation.
        item: Rc<CustomizeItem>,
        /// Mutation to apply to the snapshot's resource after input is accepted.
        action: CustomizePromptAction,
    },
}

/// Closed prompt continuations, held by UI and interpreted at the command input boundary.
pub enum PromptContinuation {
    /// Collects command-prompt responses and substitutes them into prepared commands.
    CommandPrompt(CommandPromptState),
    /// Gates a command list on confirmation from the client that opened the prompt.
    Confirm {
        /// Original client whose liveness and confirmation authorize command execution.
        client: ClientKey,
        /// Waiting command, confirmation policy and command list retained until delivery.
        state: ConfirmBeforeState,
    },
    /// Sends incremental selection input to the captured switch-mode instance.
    Switch(ModeId),
    /// Searches only the tree instance identified by the weak target.
    TreeSearch(TreePromptTarget),
    /// Updates the filter only on the tree instance identified by the weak target.
    TreeFilter(TreePromptTarget),
    /// Runs a choose-tree command or kill-confirmation policy on a live tree.
    TreeAction {
        /// Exact tree and current input client to resolve before executing the action.
        target: TreePromptTarget,
        /// Choose-tree operation selected when the prompt was opened.
        action: WindowTreePromptAction,
    },
    /// Confirms the reset or unset operation stored by a live customize mode.
    CustomizeConfirm {
        /// Exact customize tree and input-client slot retained for confirmation.
        target: TreePromptTarget,
        /// Whether the change applies to tagged rows instead of the current row.
        tagged: bool,
    },
    /// Applies accepted input to a captured customize resource after revalidation.
    CustomizeEdit {
        /// Exact customize tree and input-client slot used for delivery.
        target: TreePromptTarget,
        /// Shared row snapshot identifying the resource and scope being edited.
        item: Rc<CustomizeItem>,
        /// Resource mutation selected when the prompt was opened.
        action: CustomizePromptAction,
    },
}

impl PromptContinuation {
    /// Returns only explicitly retained resources; all other continuation data is ordinary ownership.
    pub fn release(self, pins: ClientPins<'_>) {
        let Self::CommandPrompt(mut state) = self else {
            return;
        };
        if let Some(pin) = state
            .state
            .take_pin()
        {
            pins.release(pin);
        }
    }
}
