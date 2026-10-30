use crate::kernel::key::Key;
use crate::kernel::model_key::{ClientKey, SessionKey, WinLinkKey};
use crate::kernel::mouse::MouseEvent;
use crate::kernel::queue_item::QueueItemId;
use crate::kernel::target::ResolvedTarget;
use crate::language::Args;
use crate::ui::mode::ModeKind;
use crate::ui::mode::panes::WindowPanesFlags;

pub use probe::ModeProbe;

/// Optional command provenance, target and mutable arguments borrowed during mode initialization.
/// Missing fields allow modes to be entered without a command-queue invocation.
pub struct ModeInitArgs<'a> {
    pub item: Option<QueueItemId>,
    pub target: Option<&'a ResolvedTarget>,
    pub arguments: Option<&'a mut Args>,
}

/// One key dispatch with an optional originating client and mutable mouse event.
/// Registry keys do not pin their objects, and the mouse borrow must not escape the callback.
pub struct ModeKeyArgs<'a> {
    pub client: Option<ClientKey>,
    pub key: Key,
    pub mouse: Option<&'a mut MouseEvent>,
}

/// Borrowed command arguments and optional execution targets for a mode command callback.
/// Object keys identify context without extending object lifetimes.
pub struct ModeCommandArgs<'a> {
    pub client: Option<ClientKey>,
    pub session: Option<SessionKey>,
    pub winlink: Option<WinLinkKey>,
    pub arguments: &'a Args,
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

#[cfg(not(any(test, feature = "test-support")))]
pub mod probe {
    use super::WindowModeDescriptor;
    use crate::format::FormatTree;
    use crate::kernel::model_key::PaneKey;
    use crate::ui::mode::{ModeCtx, ModeFreed};
    use crate::ui::pane_ui_state::PaneUiState;

    /// Uninhabited outside tests: production modes cannot carry fixture callbacks.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum ModeProbe {}

    /// Eliminates the unreachable fixture teardown without adding a production callback path.
    pub(crate) fn free(probe: ModeProbe, _: &mut ModeCtx<'_>) -> ModeFreed {
        match probe {}
    }

    /// Eliminates the unreachable fixture resize.
    pub(crate) fn resize(probe: ModeProbe, _: &mut ModeCtx<'_>, _: (u32, u32)) {
        match probe {}
    }

    /// Eliminates the unreachable fixture update.
    pub(crate) fn update(probe: ModeProbe, _: &mut ModeCtx<'_>) {
        match probe {}
    }

    /// Eliminates the unreachable fixture style refresh.
    pub(crate) fn style_changed(probe: ModeProbe, _: &mut ModeCtx<'_>) {
        match probe {}
    }

    /// Eliminates the unreachable fixture format callbacks.
    pub(crate) fn formats(probe: ModeProbe, _: &PaneUiState, _: PaneKey, _: &mut FormatTree) {
        match probe {}
    }

    /// Eliminates the unreachable fixture key table.
    pub(crate) fn key_table(probe: ModeProbe, _: &mut ModeCtx<'_>) -> Option<&'static str> {
        match probe {}
    }

    /// Eliminates the unreachable fixture metadata.
    pub(crate) fn metadata(probe: ModeProbe) -> &'static WindowModeDescriptor {
        match probe {}
    }
}

/// Test modes with fixture callbacks, for this crate's tests and other crates' tests. The key handler is type-erased:
/// key input belongs to command, which owns the handler's type (`command::interaction::mode::dispatch`), so ui does
/// not name the context above it; every other callback takes ui's own inputs.
#[cfg(any(test, feature = "test-support"))]
pub mod probe {
    use std::any::Any;
    use std::{fmt, ptr};

    use super::WindowModeDescriptor;
    use crate::format::FormatTree;
    use crate::kernel::model_key::PaneKey;
    use crate::ui::mode::panes::WindowPanesFlags;
    use crate::ui::mode::{ModeCtx, ModeFreed, ModeKind};
    use crate::ui::pane_ui_state::PaneUiState;
    use std::{cell::RefCell, rc::Rc};

    /// A fixture VIEW callback: ui's own mode inputs plus per-callback arguments.
    type ModeCallback<Args, Output = ()> = for<'a> fn(&mut ModeCtx<'a>, Args) -> Output;
    /// A fixture format callback, reading fixture state through [`ModeFormatContext`].
    type ModeFormatsCallback = fn(&ModeFormatContext<'_>, &mut FormatTree);

    /// Fixture identity preserves the descriptor's original static address semantics.
    #[derive(Clone, Copy)]
    pub struct ModeProbe(&'static ModeFixture);

    impl ModeProbe {
        /// The static fixture this mode kind names.
        pub fn fixture(self) -> &'static ModeFixture {
            self.0
        }
    }

    impl PartialEq for ModeProbe {
        fn eq(&self, other: &Self) -> bool {
            ptr::eq(self.0, other.0)
        }
    }

    impl Eq for ModeProbe {}

    impl fmt::Debug for ModeProbe {
        fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter
                .debug_tuple("ModeProbe")
                .field(
                    &self
                        .0
                        .descriptor
                        .name,
                )
                .finish()
        }
    }

    /// Explicit fixture state access, without a root or a mode-dispatch lifetime.
    pub struct ModeFormatContext<'a> {
        panes: &'a PaneUiState,
        pane: PaneKey,
    }

    impl<'a> ModeFormatContext<'a> {
        /// Returns the pane state borrow retained for this format callback.
        pub fn panes(&self) -> &'a PaneUiState {
            self.panes
        }

        /// Returns the pane whose mode formats are being expanded.
        pub fn pane(&self) -> PaneKey {
            self.pane
        }

        /// Clones fixture state before releasing the companion borrow; the type matches its initializer.
        pub fn state<T: 'static>(&self) -> Rc<RefCell<T>> {
            self.panes
                .assert_unborrowed();
            let records = self
                .panes
                .records()
                .borrow();
            let pane = records
                .get(self.pane)
                .expect("fixture pane is registered");
            let id = pane
                .current_mode_id()
                .expect("fixture mode is current");
            pane.mode_entry(id)
                .state()
                .state::<T>()
        }
    }

    /// Independent callback witnesses whose descriptor uses the production storage type.
    pub struct ModeFixture {
        descriptor: WindowModeDescriptor,
        free: ModeCallback<()>,
        resize: Option<ModeCallback<(u32, u32)>>,
        update: Option<ModeCallback<()>>,
        style_changed: Option<ModeCallback<()>>,
        key: Option<&'static (dyn Any + Send + Sync)>,
        key_table: Option<ModeCallback<(), &'static str>>,
        formats: Option<ModeFormatsCallback>,
    }

    impl ModeFixture {
        /// Binds callbacks to a self-referencing static fixture, keeping its identity stable.
        pub const fn new(
            this: &'static ModeFixture,
            name: &'static str,
            flags: WindowPanesFlags,
            free: ModeCallback<()>,
        ) -> Self {
            Self {
                descriptor: WindowModeDescriptor::new(ModeKind::Probe(ModeProbe(this)), name, flags),
                free,
                resize: None,
                update: None,
                style_changed: None,
                key: None,
                key_table: None,
                formats: None,
            }
        }

        /// Borrows the fixture's presentation metadata without changing its identity.
        pub fn descriptor(&self) -> &WindowModeDescriptor {
            &self.descriptor
        }

        /// Returns the optional fixture key handler, which command dispatch recovers by its type.
        pub fn key(&self) -> Option<&'static (dyn Any + Send + Sync)> {
            self.key
        }

        /// Sets the resize witness during static fixture initialization.
        pub const fn set_resize(&mut self, resize: Option<ModeCallback<(u32, u32)>>) {
            self.resize = resize;
        }

        /// Sets the update witness during static fixture initialization.
        pub const fn set_update(&mut self, update: Option<ModeCallback<()>>) {
            self.update = update;
        }

        /// Sets the key witness during static fixture initialization: a `static` holding the command's key handler.
        pub const fn set_key(&mut self, key: &'static (dyn Any + Send + Sync)) {
            self.key = Some(key);
        }

        /// Sets the format witness during static fixture initialization.
        pub const fn set_formats(&mut self, formats: Option<ModeFormatsCallback>) {
            self.formats = formats;
        }
    }

    /// Runs the fixture's teardown; fixtures never ask for an unzoom, redraw or pin release.
    pub(crate) fn free(probe: ModeProbe, context: &mut ModeCtx<'_>) -> ModeFreed {
        (probe
            .fixture()
            .free)(context, ());
        ModeFreed::default()
    }

    /// Runs the fixture's resize witness, if it set one.
    pub(crate) fn resize(probe: ModeProbe, context: &mut ModeCtx<'_>, size: (u32, u32)) {
        if let Some(callback) = probe
            .fixture()
            .resize
        {
            callback(context, size);
        }
    }

    /// Runs the fixture's update witness, if it set one.
    pub(crate) fn update(probe: ModeProbe, context: &mut ModeCtx<'_>) {
        if let Some(callback) = probe
            .fixture()
            .update
        {
            callback(context, ());
        }
    }

    /// Runs the fixture's style-change witness, if it set one.
    pub(crate) fn style_changed(probe: ModeProbe, context: &mut ModeCtx<'_>) {
        if let Some(callback) = probe
            .fixture()
            .style_changed
        {
            callback(context, ());
        }
    }

    /// Runs the fixture's format witness, if it set one, with only the pane state it may read.
    pub(crate) fn formats(probe: ModeProbe, panes: &PaneUiState, pane: PaneKey, tree: &mut FormatTree) {
        if let Some(callback) = probe
            .fixture()
            .formats
        {
            callback(
                &ModeFormatContext {
                    panes,
                    pane,
                },
                tree,
            );
        }
    }

    /// The fixture's key table, if it set a key-table witness.
    pub(crate) fn key_table(probe: ModeProbe, context: &mut ModeCtx<'_>) -> Option<&'static str> {
        probe
            .fixture()
            .key_table
            .map(|callback| callback(context, ()))
    }

    /// The fixture's own descriptor, whose static address is the fixture's identity.
    pub(crate) fn metadata(probe: ModeProbe) -> &'static WindowModeDescriptor {
        &probe
            .fixture()
            .descriptor
    }
}

#[cfg(test)]
mod tests {
    mod mode_descriptors {
        use crate::ui::mode::buffer::WINDOW_BUFFER_MODE;
        use crate::ui::mode::client::WINDOW_CLIENT_MODE;
        use crate::ui::mode::clock::WINDOW_CLOCK_MODE;
        use crate::ui::mode::copy::{WINDOW_COPY_MODE, WINDOW_VIEW_MODE};
        use crate::ui::mode::customize::lifecycle::WINDOW_CUSTOMIZE_MODE;
        use crate::ui::mode::panes::WINDOW_PANES_MODE;
        use crate::ui::mode::switch::WINDOW_SWITCH_MODE;
        use crate::ui::mode::tree::WINDOW_TREE_MODE;

        /// Given the nine window modes, when inspecting descriptors, then their names and identities stay distinct.
        #[test]
        fn names_and_static_identities_match_the_window_modes() {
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
                    assert!(!std::ptr::eq(mode, other), "mode {name:?} shares a descriptor");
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
            use crate::ui::mode::ModeKind;
            use crate::ui::mode::descriptor::WindowModeDescriptor;
            use crate::ui::mode::panes::WindowPanesFlags;

            static COPY_ALIAS: WindowModeDescriptor =
                WindowModeDescriptor::new(ModeKind::Copy, "copy-mode", WindowPanesFlags::empty());

            assert!(!std::ptr::eq(&COPY_ALIAS, &WINDOW_COPY_MODE));
            assert!(
                COPY_ALIAS
                    .kind()
                    .same_as(WINDOW_COPY_MODE.kind())
            );
            assert!(std::ptr::eq(
                COPY_ALIAS
                    .kind()
                    .metadata(),
                &WINDOW_COPY_MODE
            ));
        }
    }
}
