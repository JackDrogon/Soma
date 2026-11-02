use std::rc::Rc;

use bstr::BString;
use soma_id::model_key::{ClientKey, ClientPin};
use soma_id::queue_item::QueueItemId;
use soma_id::resolved_target::ResolvedTarget;
use soma_language::cmd_list::CmdList;
use soma_language::cmd_parse_flags::CmdParseFlags;
use soma_language::target::FindFlags;

/// A deferred command argument and its retained client, mirroring `args_command_state`.
/// Owners explicitly return the pin at their free boundary; dropping this data runs no release effects.
#[derive(Default)]
pub struct PreparedCommand {
    retained_client: Option<ClientPin>,
    /// A shared `{ }` block, bypassing text expansion and client retention.
    commands: Option<Rc<CmdList>>,
    command: BString,
    origin: PreparedOrigin,
}

/// Owned parse provenance and non-owning target identities for repeated command instantiation.
pub struct PreparedOrigin {
    /// Parser policy and progress flags preserved across instantiation attempts.
    pub flags: CmdParseFlags,
    /// Raw source filename used to attribute diagnostics, if one was supplied.
    pub file: Option<BString>,
    /// Source line passed to the parser and updated with its progress.
    pub line: u32,
    /// Waiting queue item to associate with parsing, when preparation requested a wait.
    pub item: Option<QueueItemId>,
    /// Target client identity retained separately by the prepared command's pin.
    pub client: Option<ClientKey>,
    /// Resolved session, window, and pane identities captured during preparation.
    pub target: ResolvedTarget,
    /// Lookup policy used to reconstruct the target state independently of its identities.
    pub find_flags: FindFlags,
}

impl Default for PreparedOrigin {
    fn default() -> Self {
        Self {
            flags: CmdParseFlags::empty(),
            file: None,
            line: 0,
            item: None,
            client: None,
            target: ResolvedTarget::ZEROED,
            find_flags: FindFlags::empty(),
        }
    }
}

impl PreparedCommand {
    /// Stores the client pin retained during command preparation.
    pub fn set_retained_client(&mut self, retained_client: Option<ClientPin>) {
        self.retained_client = retained_client;
    }

    /// Borrows the shared command block, when preparation bypassed text expansion.
    pub fn commands(&self) -> &Option<Rc<CmdList>> {
        &self.commands
    }

    /// Stores the shared command block used for later instantiation.
    pub fn set_commands(&mut self, commands: Option<Rc<CmdList>>) {
        self.commands = commands;
    }

    /// Borrows the prepared command text without copying its bytes.
    pub fn command(&self) -> &BString {
        &self.command
    }

    /// Replaces the prepared command text for subsequent instantiation.
    pub fn set_command(&mut self, command: BString) {
        self.command = command;
    }

    /// Mutably borrows provenance so parser progress can be recorded after each attempt.
    pub fn origin_mut(&mut self) -> &mut PreparedOrigin {
        &mut self.origin
    }

    /// Transfers the retained client for explicit release outside owner borrows.
    pub fn take_pin(&mut self) -> Option<ClientPin> {
        self.retained_client
            .take()
    }
}
