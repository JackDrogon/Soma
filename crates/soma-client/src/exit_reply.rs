use bstr::BString;

/// What the server owes a client when it exits; encoded in `server::client_loop::check_exit`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExitReply {
    /// `MSG_EXIT`: status and optional reason (an empty reason is still a present field).
    Exit {
        /// Process exit status reported to the client.
        status: i32,
        /// Optional raw-byte reason; an empty message remains distinct from no message.
        message: Option<BString>,
    },
    /// `MSG_SHUTDOWN`.
    Shutdown,
    /// `MSG_DETACH` / `MSG_DETACHKILL` with the session name captured when detach was requested.
    Detach {
        /// Selects ordinary detach or a request to hang up the client's parent.
        mode: DetachMode,
        /// Session name captured when detach was requested.
        session: BString,
    },
}

impl Default for ExitReply {
    fn default() -> Self {
        Self::Exit {
            status: 0,
            message: None,
        }
    }
}

impl ExitReply {
    /// C never sends a return status after selecting detach or shutdown, so those replies ignore it.
    pub(crate) fn set_status(&mut self, code: i32) {
        if let Self::Exit {
            status,
            ..
        } = self
        {
            *status = code;
        }
    }

    /// C never sends a return reason after selecting detach or shutdown, so those replies ignore it.
    pub(crate) fn set_message(&mut self, reason: BString) {
        if let Self::Exit {
            message,
            ..
        } = self
        {
            *message = Some(reason);
        }
    }

    /// Loss releases captured bytes without changing the committed reply kind or return status.
    pub(crate) fn release_bytes(&mut self) {
        match self {
            Self::Exit {
                message,
                ..
            } => *message = None,
            Self::Detach {
                session,
                ..
            } => *session = BString::default(),
            Self::Shutdown => {}
        }
    }
}

/// How a detached client leaves its terminal, upstream's choice between `MSG_DETACH` and `MSG_DETACHKILL`:
/// `KillParent` makes the client process send SIGHUP to its parent as it exits (`client.c`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DetachMode {
    /// Leaves the session without signalling the client process's parent.
    Detach,
    /// Makes the client send SIGHUP to its parent as it exits.
    KillParent,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_return_replies_ignore_status_and_message() {
        for expected in [
            ExitReply::Shutdown,
            ExitReply::Detach {
                mode: DetachMode::KillParent,
                session: BString::from(b"session-\xff"),
            },
        ] {
            let mut reply = expected.clone();
            reply.set_status(7);
            assert_eq!(reply, expected);
            reply.set_message(BString::from(b"reason-\xfe"));
            assert_eq!(reply, expected);
        }
    }
}
