use soma_kernel::key::key::Key;
use soma_kernel::model_key::{ClientKey, SessionKey, WinLinkKey};
use soma_kernel::mouse::MouseEvent;
use soma_kernel::queue_item::QueueItemId;
use soma_kernel::target::ResolvedTarget;
use soma_language::args::Args;

use crate::mode::kind::ModeKind;
use crate::mode::panes::flags::WindowPanesFlags;

/// Optional command provenance, target and mutable arguments borrowed during mode initialization.
/// Missing fields allow modes to be entered without a command-queue invocation.
pub struct ModeInitArgs<'a> {
    /// Queue invocation that entered the mode, absent for entry outside command execution.
    pub item: Option<QueueItemId>,
    /// Resolved command target supplied to initialize the mode's selection and scope.
    pub target: Option<&'a ResolvedTarget>,
    /// Parsed entry arguments the initializer may consume or adjust.
    pub arguments: Option<&'a mut Args>,
}

/// One key dispatch with an optional originating client and mutable mouse event.
/// Registry keys do not pin their objects, and the mouse borrow must not escape the callback.
pub struct ModeKeyArgs<'a> {
    /// Client associated with the input, absent for clientless dispatch.
    pub client: Option<ClientKey>,
    /// Encoded key, including modifiers or a mouse-event key code.
    pub key: Key,
    /// Mouse coordinates and state available to the handler for this dispatch only.
    pub mouse: Option<&'a mut MouseEvent>,
}

/// Borrowed command arguments and optional execution targets for a mode command callback.
/// Object keys identify context without extending object lifetimes.
pub struct ModeCommandArgs<'a> {
    /// Client issuing the mode command, if one is associated with the invocation.
    pub client: Option<ClientKey>,
    /// Session context used by the mode command for target resolution and output.
    pub session: Option<SessionKey>,
    /// Window link supplying the command's session-relative window context.
    pub winlink: Option<WinLinkKey>,
    /// Parsed invocation arguments borrowed for the duration of the command callback.
    pub arguments: &'a Args,
    /// Optional mouse state forwarded from the invocation for selection or movement commands.
    pub mouse: Option<&'a mut MouseEvent>,
}

/// Immutable presentation metadata for a typed mode kind, with no callback slots.
pub struct WindowModeDescriptor {
    name: &'static str,
    flags: WindowPanesFlags,
    kind: ModeKind,
}

impl WindowModeDescriptor {
    /// Defines data for a production kind; behaviour is selected separately at dispatch time.
    /// List-mode default templates are format constants (`format::pane_presentation_access`), not descriptor data.
    pub(crate) const fn new(kind: ModeKind, name: &'static str, flags: WindowPanesFlags) -> Self {
        Self {
            name,
            flags,
            kind,
        }
    }

    /// Returns the typed identity independently of this metadata's address.
    pub fn kind(&self) -> ModeKind {
        self.kind
    }

    /// Returns the static display name independently of the descriptor borrow.
    pub fn name(&self) -> &'static str {
        self.name
    }

    /// Returns the mode's display and stacking policies.
    pub fn flags(&self) -> WindowPanesFlags {
        self.flags
    }
}

#[cfg(test)]
mod tests {
    mod mode_descriptors {
        use crate::mode::buffer::buffer_mode_state::WINDOW_BUFFER_MODE;
        use crate::mode::client::client_mode_state::WINDOW_CLIENT_MODE;
        use crate::mode::clock::clock_mode::WINDOW_CLOCK_MODE;
        use crate::mode::copy::mode::{WINDOW_COPY_MODE, WINDOW_VIEW_MODE};
        use crate::mode::customize::lifecycle::WINDOW_CUSTOMIZE_MODE;
        use crate::mode::panes::display_panes_mode_state::WINDOW_PANES_MODE;
        use crate::mode::switch::WINDOW_SWITCH_MODE;
        use crate::mode::tree::window_tree_mode_state::WINDOW_TREE_MODE;

        /// Given the nine window modes, when inspecting descriptors, then their names and identities stay distinct.
        #[test]
        fn names_and_static_identities_match_the_window_modes() {
            use std::ptr;
            // Given
            let modes = [
                (&WINDOW_TREE_MODE, "tree-mode"),
                (&WINDOW_SWITCH_MODE, "switch-mode"),
                (&WINDOW_PANES_MODE, "panes-mode"),
                (&WINDOW_CLOCK_MODE, "clock-mode"),
                (&WINDOW_CLIENT_MODE, "client-mode"),
                (&WINDOW_BUFFER_MODE, "buffer-mode"),
                (&WINDOW_CUSTOMIZE_MODE, "options-mode"),
                (&WINDOW_COPY_MODE, "copy-mode"),
                (&WINDOW_VIEW_MODE, "view-mode"),
            ];

            // When / Then
            for (index, &(mode, name)) in modes
                .iter()
                .enumerate()
            {
                assert_eq!(mode.name, name, "mode {index}");
                assert_eq!(
                    mode.kind()
                        .metadata()
                        .name,
                    name,
                    "kind {index}"
                );
                for &(other, _) in &modes[index + 1..] {
                    assert!(!ptr::eq(mode, other), "mode {name:?} shares a descriptor");
                    assert!(
                        !mode
                            .kind()
                            .same_as(other.kind()),
                        "mode {name:?} shares a kind"
                    );
                }
            }
        }

        /// Equal kinds select canonical metadata even when the admission descriptor has another address.
        #[test]
        fn metadata_addresses_do_not_define_production_identity() {
            use std::ptr;

            use crate::mode::descriptor::WindowModeDescriptor;
            use crate::mode::kind::ModeKind;
            use crate::mode::panes::flags::WindowPanesFlags;

            static COPY_ALIAS: WindowModeDescriptor =
                WindowModeDescriptor::new(ModeKind::Copy, "copy-mode", WindowPanesFlags::empty());

            assert!(!ptr::eq(&COPY_ALIAS, &WINDOW_COPY_MODE));
            assert!(
                COPY_ALIAS
                    .kind()
                    .same_as(WINDOW_COPY_MODE.kind())
            );
            assert!(ptr::eq(
                COPY_ALIAS
                    .kind()
                    .metadata(),
                &WINDOW_COPY_MODE
            ));
        }
    }
}
