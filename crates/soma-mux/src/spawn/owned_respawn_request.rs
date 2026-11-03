use std::mem;

use bstr::BString;
use soma_environ::environment::Environment;
use soma_error::error::Result;
use soma_id::model_key::{PaneKey, SessionKey, WinLinkKey, WindowKey};
use soma_id::queue_item::{QueueFlow, QueueItemId};
use soma_turn::completion::{self, Completer, Completion};

use super::flags::SpawnFlags;
use crate::mux_borrow::MuxBorrow;
use crate::session::sessions::Sessions;
use crate::window::windows::Windows;

/// Scope of a deferred respawn: preserve one pane or replace the window's pane set.
/// Copied policy used during validation; it does not own or pin either target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RespawnTarget {
    /// Replaces the process in one existing pane while retaining that pane's identity.
    Pane,
    /// Replaces the window's pane set while retaining the window's identity.
    Window,
}

/// Command inputs frozen when a respawn is prepared, consumed once when it runs.
/// The cwd is already expanded and absolute; `None` keeps the pane's stored cwd.
#[derive(Default)]
pub struct RespawnInputs {
    /// Owned command arguments captured before the deferred close begins.
    pub argv: Vec<BString>,
    /// Captured child-environment overlay, including the prepared PATH inheritance.
    pub environment: Environment,
    /// Expanded absolute working directory, or `None` to reuse the pane's stored directory.
    pub cwd: Option<BString>,
    /// Spawn policy captured at admission rather than recomputed after endpoint closure.
    pub flags: SpawnFlags,
}

/// Deferred, owned command snapshot retained while pane endpoints finish closing.
/// Pins session/window storage but not the winlink or pane. Execution revalidates
/// keys and the original session window index, rejecting replacement windows at
/// that index. Command consumers explicitly return its pins; shutdown simply drops the snapshot.
#[must_use]
pub struct OwnedRespawnRequest {
    item: QueueItemId,
    session: SessionKey,
    window: WindowKey,
    pane: Option<PaneKey>,
    window_index: i32,
    inputs: RespawnInputs,
    completion: Option<Completer<Result<QueueFlow>>>,
}

impl OwnedRespawnRequest {
    /// Pins the validated session then window and takes ownership of the frozen inputs.
    /// The session and window must be registered, and `pane` is `None` for a window respawn.
    /// Consumers must return the identities from `into_pins` to the releasing use case.
    pub fn pin(
        input: MuxBorrow<'_>,
        item: QueueItemId,
        session: SessionKey,
        window: WindowKey,
        window_index: i32,
        pane: Option<PaneKey>,
        inputs: RespawnInputs,
    ) -> Self {
        Sessions::new(input).pin(session, b"respawn request");
        Windows::new(input).retain_window(window, b"respawn request");
        Self {
            item,
            session,
            window,
            pane,
            window_index,
            inputs,
            completion: None,
        }
    }

    /// Gives the command the result source while lifecycle retains only its sender.
    pub fn wait_for_commit(&mut self) -> Completion<Result<QueueFlow>> {
        let (completion, committed) = completion::completion();
        self.completion = Some(completion);
        committed
    }

    /// Transfers delivery so the caller can release pins before waking the command.
    pub fn take_completion(&mut self) -> Option<Completer<Result<QueueFlow>>> {
        self.completion
            .take()
    }

    /// Consumes the snapshot and transfers its two pin identities to the command-side release point.
    pub fn into_pins(self) -> (SessionKey, WindowKey) {
        (self.session, self.window)
    }

    /// The queue item completed or reported by this request.
    pub fn item(&self) -> QueueItemId {
        self.item
    }

    /// The pinned session that owns the respawned window link.
    pub fn session(&self) -> SessionKey {
        self.session
    }

    /// The retained pane for a pane respawn; `None` replaces the window's pane set.
    pub fn pane(&self) -> Option<PaneKey> {
        self.pane
    }

    /// Transfers the frozen inputs to the single run; later calls see empty defaults.
    pub fn take_inputs(&mut self) -> RespawnInputs {
        mem::take(&mut self.inputs)
    }

    /// Revalidates deferred identities without borrowing targets across execution.
    /// Returns `None` for missing session/window/pane, missing original window index,
    /// or a replacement link to another window; a new link to the same window is allowed.
    pub fn target_winlink(&self, input: MuxBorrow<'_>) -> Option<WinLinkKey> {
        input.with_registry(|registry| {
            let session = registry.session(self.session)?;
            registry.window(self.window)?;
            if let Some(pane) = self.pane {
                registry.pane(pane)?;
            }
            let key = session
                .windows()
                .get(&self.window_index)
                .copied()?;
            let winlink = registry.winlink(key)?;
            (winlink.window_key() == Some(self.window)).then_some(key)
        })
    }
}
