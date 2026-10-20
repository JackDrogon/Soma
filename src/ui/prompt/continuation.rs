use super::{PromptFlags, PromptKind};
use crate::client::ClientPins;
use crate::kernel::model_key::{ClientKey, PaneKey};
use crate::kernel::queue_item::QueueItemId;
use crate::language::CmdList;
use crate::queue::PreparedCommand;
use crate::ui::mode::customize::customize_item::CustomizeItem;
use crate::ui::mode::id::ModeId;
use crate::ui::mode::list::mode_tree::WeakModeTree;
use crate::ui::pane::prompt::PanePrompt;
use bstr::BString;
use std::cell::Cell;
use std::rc::Rc;

/// Client routing captured by the status and pane prompt adapters.
#[derive(Default)]
pub enum PromptClient {
    #[default]
    Direct,
    Status(ClientKey),
    Pane {
        pane: PaneKey,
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
    pub input: Option<BString>,
    pub prompt: BString,
}

/// Confirmation data; freeing it does not continue its waiting command.
pub struct ConfirmBeforeState {
    pub item: Option<QueueItemId>,
    pub cmdlist: Rc<CmdList>,
    pub confirm_key: u8,
    pub default_yes: bool,
}

/// Exact weak tree identity and the transient client selected by tree input.
pub struct TreePromptTarget {
    pub tree: WeakModeTree,
    pub client: Rc<Cell<Option<ClientKey>>>,
}

/// The choose-tree action selected when its prompt is opened.
#[derive(Clone, Copy)]
pub enum WindowTreePromptAction {
    Command,
    KillCurrent,
    KillTagged,
}

/// The customize edit selected when its row snapshot is captured.
#[derive(Clone, Copy)]
pub enum CustomizePromptAction {
    SetEnvironment,
    AddOption,
    AddEnvironment,
    SetOption,
    SetArrayKey,
    SetCommand,
    SetNote,
    AddKey,
}

/// A tree prompt's policy before its weak routing identity is installed.
pub enum TreePromptAction {
    Search,
    Filter,
    Tree(WindowTreePromptAction),
    CustomizeConfirm(bool),
    CustomizeEdit {
        item: Rc<CustomizeItem>,
        action: CustomizePromptAction,
    },
}

/// Closed prompt continuations, held by UI and interpreted at the command input boundary.
pub enum PromptContinuation {
    CommandPrompt(CommandPromptState),
    Confirm {
        client: ClientKey,
        state: ConfirmBeforeState,
    },
    Switch(ModeId),
    TreeSearch(TreePromptTarget),
    TreeFilter(TreePromptTarget),
    TreeAction {
        target: TreePromptTarget,
        action: WindowTreePromptAction,
    },
    CustomizeConfirm {
        target: TreePromptTarget,
        tagged: bool,
    },
    CustomizeEdit {
        target: TreePromptTarget,
        item: Rc<CustomizeItem>,
        action: CustomizePromptAction,
    },
    #[allow(dead_code, reason = "the probe payload is deliberately uninhabited outside tests")]
    Probe(probe::PromptProbe),
}

impl PromptContinuation {
    /// Returns only explicitly retained resources; all other continuation data is ordinary ownership.
    pub fn release(self, pins: ClientPins<'_>) {
        match self {
            Self::CommandPrompt(mut state) => {
                if let Some(pin) = state
                    .state
                    .take_pin()
                {
                    pins.release(pin);
                }
            }
            Self::Probe(probe) => probe::release(probe),
            _ => {}
        }
    }
}

/// Production cannot construct an arbitrary prompt callback.
#[cfg(not(test))]
pub mod probe {
    /// No production prompt can construct an arbitrary input observer.
    pub enum PromptProbe {}

    /// Eliminates the unreachable observer without invoking production callbacks.
    pub(super) fn release(probe: PromptProbe) {
        match probe {}
    }
}

/// Input-stack observers use the production continuation representation.
#[cfg(test)]
pub(crate) mod probe {
    use super::super::{PromptKeyResult, PromptResult};
    use crate::command::CommandBorrow;
    use crate::kernel::model_key::ClientKey;

    type InputObserver =
        dyn FnMut(CommandBorrow<'_>, Option<ClientKey>, Option<&[u8]>, PromptKeyResult) -> PromptResult;

    pub(crate) struct PromptProbe {
        input: Box<InputObserver>,
        on_free: Option<Box<dyn FnOnce()>>,
    }

    impl PromptProbe {
        /// Owns the input observer and its optional one-shot release observer.
        pub fn new(input: Box<InputObserver>, on_free: Option<Box<dyn FnOnce()>>) -> Self {
            Self {
                input,
                on_free,
            }
        }

        /// Mutably borrows the input observer for synchronous delivery.
        pub fn input_mut(&mut self) -> &mut Box<InputObserver> {
            &mut self.input
        }
    }

    pub(crate) fn input(
        callback: impl FnMut(CommandBorrow<'_>, Option<ClientKey>, Option<&[u8]>, PromptKeyResult) -> PromptResult
        + 'static,
    ) -> super::PromptContinuation {
        super::PromptContinuation::Probe(PromptProbe {
            input: Box::new(callback),
            on_free: None,
        })
    }

    pub(super) fn release(mut probe: PromptProbe) {
        if let Some(on_free) = probe
            .on_free
            .take()
        {
            on_free();
        }
    }
}
