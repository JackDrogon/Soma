use crate::kernel::model_key::{ClientKey, ClientPin};
use crate::kernel::queue_item::QueueItemId;
use crate::kernel::target::{FindFlags, ResolvedTarget};
use crate::language::{CmdList, CmdParseFlags};
use bstr::BString;
use std::rc::Rc;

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
    pub flags: CmdParseFlags,
    pub file: Option<BString>,
    pub line: u32,
    pub item: Option<QueueItemId>,
    pub client: Option<ClientKey>,
    pub target: ResolvedTarget,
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
