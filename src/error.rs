//! The crate's one error type, [`Error`] = `xerror::Error<Code>`.
//!
//! Two levels, named after the domain model: a [`Code`] variant is a bounded context and its [`Category`]; the
//! context's enum lists the rules it enforces, each variant named aggregate first (`MuxError::PaneModal`,
//! `MuxError::SessionDuplicate { name }`) and carrying only data. An error stores no text: [`Message`] renders the
//! fixed tmux wording from the variant and its fields. Context messages and the backtrace are xerror's and reach only
//! the `-v` log ([`diagnostic`]).
//!
//! This file depends on nothing but std, `bstr`, `xerror` and [`ByteWriter`]: fields are bytes, numbers,
//! `io::Error`, a boxed [`Error`] or small enums defined here, never a context's own types. That keeps it a
//! shared-kernel module every context depends on, and lets it move to its own bottom crate when the crate is split.

use std::{fmt, io};

use bstr::{BStr, BString};

use crate::platform::bytes::{ByteWriter, build_bytes};

/// A failure: its context and rule ([`Code`]), the context messages added while it propagated, and the backtrace
/// sampled when it was built.
pub(crate) type Error = xerror::Error<Code>;

pub(crate) type Result<T> = std::result::Result<T, Error>;

/// Every failure Soma reports, by bounded context.
#[xerror::code]
#[derive(Debug)]
pub(crate) enum Code {
    // Domain.
    Mux(MuxError),
    Emulator(EmulatorError),
    Config(ConfigError),
    Kernel(KernelError),
    // Application and presentation.
    Command(CommandError),
    Server(ServerError),
    Client(ClientError),
    Ui(UiError),
    Tty(TtyError),
    Control(ControlError),
    Events(EventsError),
    Format(FormatError),
    // Infrastructure.
    Process(ProcessError),
    Ipc(IpcError),
}

/// The text tmux prints for a failure: raw bytes in the fixed tmux wording, which may hold non-UTF-8 user input.
pub(crate) trait Message {
    fn write_message(&self, out: &mut ByteWriter);

    fn message(&self) -> Vec<u8> {
        build_bytes(|out| self.write_message(out))
    }

    /// The message as the status line shows a parse diagnostic: only its first ASCII byte capitalized, as
    /// tmux did.
    fn capitalized_message(&self) -> Vec<u8> {
        let mut message = self.message();
        if let Some(first) = message.first_mut() {
            first.make_ascii_uppercase();
        }
        message
    }
}

/// Only the code: the context messages are diagnostics, not part of the tmux text.
impl Message for Error {
    fn write_message(&self, out: &mut ByteWriter) {
        match self.code() {
            Code::Mux(error) => error.write_message(out),
            Code::Emulator(error) => error.write_message(out),
            Code::Config(error) => error.write_message(out),
            Code::Kernel(error) => error.write_message(out),
            Code::Command(error) => error.write_message(out),
            Code::Server(error) => error.write_message(out),
            Code::Client(error) => error.write_message(out),
            Code::Ui(error) => error.write_message(out),
            Code::Tty(error) => error.write_message(out),
            Code::Control(error) => error.write_message(out),
            Code::Events(error) => error.write_message(out),
            Code::Format(error) => error.write_message(out),
            Code::Process(error) => error.write_message(out),
            Code::Ipc(error) => error.write_message(out),
        }
    }
}

/// The `-v` log's account of a failure: xerror's report (context messages, latest first, then the message) and the
/// backtrace when one was captured.
pub(crate) fn diagnostic(error: &Error) -> String {
    match error.backtrace() {
        Some(backtrace) => format!("{error}\n{backtrace}"),
        None => error.to_string(),
    }
}

/// `Display` for xerror's report — the lossy UTF-8 view of the [`Message`] — and `std::error::Error` for every
/// context. The message already names any cause, so there is no `source`.
macro_rules! contexts {
    ($($context:ty),* $(,)?) => {$(
        impl fmt::Display for $context {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Display::fmt(BStr::new(&self.message()), formatter)
            }
        }

        impl std::error::Error for $context {}
    )*};
}

contexts!(
    MuxError,
    EmulatorError,
    ConfigError,
    KernelError,
    CommandError,
    ServerError,
    ClientError,
    UiError,
    TtyError,
    ControlError,
    EventsError,
    FormatError,
    ProcessError,
    IpcError,
);

// ===== Mux: sessions, session groups, windows, winlinks, panes, layouts, spawning =====

/// The session model's rules.
#[derive(Debug)]
pub(crate) enum MuxError {
    /// A session name does not satisfy the model's naming rules.
    SessionNameInvalid {
        name: BString,
    },
    /// A session with this name already exists.
    SessionDuplicate {
        name: BString,
    },
    /// Windows cannot be moved between grouped sessions.
    SessionGroupedWindowMove,
    /// A session group name does not satisfy the model's naming rules.
    SessionGroupNameInvalid {
        name: BString,
    },
    /// A window cannot be linked between members of the same session group.
    SessionGroupWindowLink,
    /// A window name does not satisfy the model's naming rules.
    WindowNameInvalid {
        name: BString,
    },
    /// More than one window has the requested name.
    WindowNameAmbiguous {
        name: BString,
    },
    /// The window already owns a modal pane.
    WindowModalOccupied,
    /// A window could not be created for the reported reason.
    WindowCreate {
        cause: Box<Error>,
    },
    /// A window could not be respawned for the reported reason.
    WindowRespawn {
        cause: Box<Error>,
    },
    /// A window still has a running pane and cannot be respawned without replacement.
    WindowActive {
        session: BString,
        index: i32,
    },
    /// A window's pane endpoints must finish closing before respawn.
    WindowClosePending {
        session: BString,
        index: i32,
    },
    /// A layout cannot be applied to a window with no panes.
    WindowNoPanes {
        id: u32,
    },
    /// The window has only one session link, so unlinking is refused.
    WinLinkSingleSession,
    /// A session's requested window index is occupied.
    WinLinkIndexInUse {
        index: i32,
        format: WinLinkIndexFormat,
    },
    /// The destination index already links the source window.
    WinLinkSameIndex {
        index: i32,
    },
    /// No window link could be added at the requested index.
    WinLinkAdd {
        index: i32,
    },
    /// The session holds no link to the window a command needs. tmux fails without a message, so this text only
    /// reaches the `-v` log.
    WinLinkMissing,
    /// Shuffling windows up found no free index after the target. tmux fails without a message, so this text only
    /// reaches the `-v` log.
    WinLinkShuffleFull,
    /// The pane is the window's modal pane.
    PaneModal,
    /// A modal pane must be floating.
    PaneModalNotFloating,
    /// The target pane has exited and cannot receive input.
    PaneExited,
    /// Feeding stdin requires an empty pane.
    PaneNotEmpty,
    /// The operation requires a floating pane.
    PaneNotFloating,
    /// The pane is already floating and cannot be floated again.
    PaneAlreadyFloating,
    /// The source and target panes must be distinct.
    PaneSameTarget,
    /// A floating pane has no tiled neighbour to swap with in this direction.
    PaneFloatingSwap {
        down: bool,
    },
    /// A floating pane cannot be split as a tiled pane.
    PaneFloatingSplit,
    /// There is no active pane to kill.
    PaneNoActive,
    /// A pane could not be created for the reported reason.
    PaneCreate {
        cause: Box<Error>,
    },
    /// A pane could not be respawned for the reported reason.
    PaneRespawn {
        cause: Box<Error>,
    },
    /// A pane still has a process and cannot be respawned without replacement.
    PaneActive {
        session: BString,
        window_index: i32,
        pane_index: u32,
    },
    /// A pane's endpoints must finish closing before respawn.
    PaneClosePending {
        session: BString,
        window_index: i32,
        pane_index: u32,
    },
    /// A zoomed window cannot float a tiled pane.
    LayoutFloatZoomed,
    /// A zoomed window cannot tile a floating pane.
    LayoutTileZoomed,
    /// Floating the pane was refused for the reported reason.
    LayoutFloat {
        cause: Box<Error>,
    },
    /// A floating pane's width is outside the permitted range.
    LayoutFloatingWidthOutOfRange,
    /// A floating pane's height is outside the permitted range.
    LayoutFloatingHeightOutOfRange,
    /// A floating pane's requested size is outside the permitted range.
    LayoutFloatingSizeOutOfRange,
    /// A floating pane's requested adjustment produces an out-of-range size.
    LayoutFloatingChangeOutOfRange,
    /// The layout cannot make room for a new pane.
    LayoutNoSpace,
    /// A tiled split's size (`-l`) or percentage (`-p`) is not a usable number.
    LayoutTiledGeometryInvalid {
        refusal: NumberRefusal,
    },
    /// The window has more panes than the candidate layout can accommodate.
    LayoutPaneCount {
        have: u32,
        need: u32,
    },
    /// The applied layout's dimensions do not agree with its children.
    LayoutSizeMismatch,
    /// A candidate cell has no corresponding layout parse context.
    LayoutParseContextMissing,
    /// The JSON layout root must be an object.
    LayoutJsonInvalid,
    /// The layout cell's type is not recognised.
    LayoutCellTypeUnknown {
        cell_type: BString,
    },
    /// The layout cell's width is outside the permitted range.
    LayoutCellWidthOutOfRange {
        width: i64,
    },
    /// The layout cell's height is outside the permitted range.
    LayoutCellHeightOutOfRange {
        height: i64,
    },
    /// The layout cell's horizontal offset is outside the permitted range.
    LayoutCellXOffsetOutOfRange {
        offset: i64,
    },
    /// The layout cell's vertical offset is outside the permitted range.
    LayoutCellYOffsetOutOfRange {
        offset: i64,
    },
    /// A pane cell must not have children.
    LayoutPaneChildren,
    /// The layout pane index is outside the permitted range.
    LayoutPaneIndexOutOfRange {
        index: i64,
    },
    /// The layout's last-pane index is outside the permitted range.
    LayoutLastPaneIndexOutOfRange {
        index: i64,
    },
    /// The floating pane's z-index is outside the permitted range.
    LayoutFloatingZIndexOutOfRange {
        index: i64,
    },
    /// A non-pane layout node must have at least two children.
    LayoutNodeChildren,
    /// The legacy layout checksum header is malformed.
    LayoutHeaderMalformed,
    /// The legacy layout checksum does not match its body.
    LayoutChecksumInvalid,
    /// The legacy layout body cannot be parsed.
    LayoutInvalid,
    /// Data remains after the legacy layout body.
    LayoutTrailingData,
    /// The JSON layout version is not supported.
    LayoutVersionMismatch,
    /// A layout must not mark more than one pane active.
    LayoutMultipleActivePanes,
    /// A JSON layout must contain panes.
    LayoutNoPanes,
    /// Pane indexes must be unique within a layout.
    LayoutPaneIndexDuplicate,
    /// Floating pane z-indexes must be unique within a layout.
    LayoutPaneZIndexDuplicate,
    /// Last-pane indexes must be unique within a layout.
    LayoutLastPaneIndexDuplicate,
    /// The supplied layout was refused for the reported reason.
    LayoutApply {
        layout: BString,
        cause: Box<Error>,
    },
    /// Creating the pane process or its PTY failed at the spawn boundary.
    SpawnFork {
        source: io::Error,
    },
    /// A pending spawn request no longer has a live target.
    SpawnTargetGone,
    /// A respawn request cannot arrange command completion.
    SpawnCompletionUnavailable,
}

/// The existing index-in-use presentations at the attach and spawn boundaries.
#[derive(Debug)]
pub(crate) enum WinLinkIndexFormat {
    Label,
    Sentence,
}

impl Message for MuxError {
    fn write_message(&self, out: &mut ByteWriter) {
        match self {
            Self::SessionNameInvalid {
                name,
            } => {
                out.bytes(b"invalid session name: ");
                out.bytes(name);
            }
            Self::SessionDuplicate {
                name,
            } => {
                out.bytes(b"duplicate session: ");
                out.bytes(name);
            }
            Self::SessionGroupedWindowMove => out.bytes(b"can't move window, sessions are grouped"),
            Self::SessionGroupNameInvalid {
                name,
            } => {
                out.bytes(b"invalid session group name: ");
                out.bytes(name);
            }
            Self::SessionGroupWindowLink => out.bytes(b"sessions are grouped"),
            Self::WindowNameInvalid {
                name,
            } => {
                out.bytes(b"invalid window name: ");
                out.bytes(name);
            }
            Self::WindowNameAmbiguous {
                name,
            } => {
                out.bytes(b"multiple windows named ");
                out.bytes(name);
            }
            Self::WindowModalOccupied => out.bytes(b"window already has a modal pane"),
            Self::WindowCreate {
                cause,
            } => {
                out.bytes(b"create window failed: ");
                cause.write_message(out);
            }
            Self::WindowRespawn {
                cause,
            } => {
                out.bytes(b"respawn window failed: ");
                cause.write_message(out);
            }
            Self::WindowActive {
                session,
                index,
            } => {
                out.bytes(b"window ");
                out.bytes(session);
                write!(out, ":{index} still active");
            }
            Self::WindowClosePending {
                session,
                index,
            } => {
                out.bytes(b"window ");
                out.bytes(session);
                write!(out, ":{index} close pending");
            }
            Self::WindowNoPanes {
                id,
            } => write!(out, "window @{id} has no panes"),
            Self::WinLinkSingleSession => out.bytes(b"window only linked to one session"),
            Self::WinLinkIndexInUse {
                index,
                format,
            } => match format {
                WinLinkIndexFormat::Label => write!(out, "index in use: {index}"),
                WinLinkIndexFormat::Sentence => write!(out, "index {index} in use"),
            },
            Self::WinLinkSameIndex {
                index,
            } => write!(out, "same index: {index}"),
            Self::WinLinkAdd {
                index,
            } => write!(out, "couldn't add window {index}"),
            Self::WinLinkMissing => out.bytes(b"window is not linked to the session"),
            Self::WinLinkShuffleFull => out.bytes(b"no free window index to shuffle up"),
            Self::PaneModal => out.bytes(b"pane is modal"),
            Self::PaneModalNotFloating => out.bytes(b"modal pane must be floating"),
            Self::PaneExited => out.bytes(b"target pane has exited"),
            Self::PaneNotEmpty => out.bytes(b"pane is not empty"),
            Self::PaneNotFloating => out.bytes(b"pane is not floating"),
            Self::PaneAlreadyFloating => out.bytes(b"pane is already floating"),
            Self::PaneSameTarget => out.bytes(b"source and target panes must be different"),
            Self::PaneFloatingSwap {
                down,
            } => out.bytes(if *down {
                b"cannot swap down on floating pane"
            } else {
                b"cannot swap up on floating pane"
            }),
            Self::PaneFloatingSplit => out.bytes(b"can't split a floating pane"),
            Self::PaneNoActive => out.bytes(b"no active pane to kill"),
            Self::PaneCreate {
                cause,
            } => {
                out.bytes(b"create pane failed: ");
                cause.write_message(out);
            }
            Self::PaneRespawn {
                cause,
            } => {
                out.bytes(b"respawn pane failed: ");
                cause.write_message(out);
            }
            Self::PaneActive {
                session,
                window_index,
                pane_index,
            } => {
                out.bytes(b"pane ");
                out.bytes(session);
                write!(out, ":{window_index}.{pane_index} still active");
            }
            Self::PaneClosePending {
                session,
                window_index,
                pane_index,
            } => {
                out.bytes(b"pane ");
                out.bytes(session);
                write!(out, ":{window_index}.{pane_index} close pending");
            }
            Self::LayoutFloatZoomed => out.bytes(b"can't float a pane while window is zoomed"),
            Self::LayoutTileZoomed => out.bytes(b"can't tile a pane while window is zoomed"),
            Self::LayoutFloat {
                cause,
            } => {
                out.bytes(b"failed to float pane: ");
                cause.write_message(out);
            }
            Self::LayoutFloatingWidthOutOfRange => out.bytes(b"invalid width"),
            Self::LayoutFloatingHeightOutOfRange => out.bytes(b"invalid height"),
            Self::LayoutFloatingSizeOutOfRange => out.bytes(b"size is too big or too small"),
            Self::LayoutFloatingChangeOutOfRange => out.bytes(b"change is too big or too small"),
            Self::LayoutNoSpace => out.bytes(b"no space for a new pane"),
            Self::LayoutTiledGeometryInvalid {
                refusal,
            } => {
                out.bytes(b"invalid tiled geometry ");
                refusal.write_message(out);
            }
            Self::LayoutPaneCount {
                have,
                need,
            } => write!(out, "have {have} panes but need {need}"),
            Self::LayoutSizeMismatch => out.bytes(b"size mismatch after applying layout"),
            Self::LayoutParseContextMissing => out.bytes(b"empty/missing layout parse context"),
            Self::LayoutJsonInvalid => out.bytes(b"invalid layout json"),
            Self::LayoutCellTypeUnknown {
                cell_type,
            } => {
                out.bytes(b"unknown cell type \"");
                out.bytes(cell_type);
                out.bytes(b"\"");
            }
            Self::LayoutCellWidthOutOfRange {
                width,
            } => write!(out, "invalid width {width}"),
            Self::LayoutCellHeightOutOfRange {
                height,
            } => write!(out, "invalid height {height}"),
            Self::LayoutCellXOffsetOutOfRange {
                offset,
            } => write!(out, "invalid x-offset {offset}"),
            Self::LayoutCellYOffsetOutOfRange {
                offset,
            } => write!(out, "invalid y-offset {offset}"),
            Self::LayoutPaneChildren => out.bytes(b"panes cannot have children"),
            Self::LayoutPaneIndexOutOfRange {
                index,
            } => write!(out, "invalid index {index}"),
            Self::LayoutLastPaneIndexOutOfRange {
                index,
            } => write!(out, "invalid last {index}"),
            Self::LayoutFloatingZIndexOutOfRange {
                index,
            } => write!(out, "invalid floating zindex {index}"),
            Self::LayoutNodeChildren => out.bytes(b"nodes must have more than one child"),
            Self::LayoutHeaderMalformed => out.bytes(b"malformed layout header"),
            Self::LayoutChecksumInvalid => out.bytes(b"invalid layout checksum"),
            Self::LayoutInvalid => out.bytes(b"invalid layout"),
            Self::LayoutTrailingData => out.bytes(b"trailing data"),
            Self::LayoutVersionMismatch => out.bytes(b"version mismatch"),
            Self::LayoutMultipleActivePanes => out.bytes(b"more than one active pane"),
            Self::LayoutNoPanes => out.bytes(b"no panes"),
            Self::LayoutPaneIndexDuplicate => out.bytes(b"duplicate pane index"),
            Self::LayoutPaneZIndexDuplicate => out.bytes(b"duplicate pane z-index"),
            Self::LayoutLastPaneIndexDuplicate => out.bytes(b"duplicate last pane index"),
            Self::LayoutApply {
                layout,
                cause,
            } => {
                cause.write_message(out);
                out.bytes(b": ");
                out.bytes(layout);
            }
            Self::SpawnFork {
                source,
            } => {
                out.bytes(b"fork failed: ");
                out.os_error(source);
            }
            Self::SpawnTargetGone => out.bytes(b"target no longer exists"),
            Self::SpawnCompletionUnavailable => out.bytes(b"command completion unavailable"),
        }
    }
}

// ===== Emulator: a pane's screens =====

/// Terminal emulation's rules.
#[derive(Debug)]
pub(crate) enum EmulatorError {
    /// Capturing the alternate screen requires a saved alternate grid.
    ScreenAlternateMissing,
}

impl Message for EmulatorError {
    fn write_message(&self, out: &mut ByteWriter) {
        match self {
            Self::ScreenAlternateMissing => out.bytes(b"no alternate screen"),
        }
    }
}

// ===== Config: options, key tables, configuration files =====

/// Configuration's rules.
#[derive(Debug)]
pub(crate) enum ConfigError {
    /// The requested option name or array syntax does not resolve to an option.
    OptionInvalid {
        name: BString,
    },
    /// No option definition has the requested name.
    OptionUnknown {
        name: OptionName,
    },
    /// The requested prefix identifies more than one option.
    OptionAmbiguous {
        name: OptionName,
    },
    /// A non-user option cannot be stored without a schema definition.
    OptionDefinitionMissing,
    /// An array operation requires an array option.
    OptionNotArray {
        name: OptionName,
    },
    /// The option or array item is already set and replacement was refused.
    OptionAlreadySet {
        name: BString,
    },
    /// This option requires a value rather than an omitted argument.
    OptionValueEmpty,
    /// An array key must be nonempty and a numeric key must fit its index range.
    OptionArrayKeyInvalid {
        key: BString,
    },
    /// Array text assignment requires a supported array element type.
    OptionArrayTypeInvalid,
    /// The default shell must be executable and suitable for launching a pane.
    OptionShellInvalid {
        value: BString,
    },
    /// The value does not satisfy the option's pattern or numeric syntax.
    OptionValueInvalid {
        value: BString,
    },
    /// The numeric value is below the option's minimum.
    OptionValueTooSmall {
        value: BString,
    },
    /// The numeric value exceeds the option's maximum.
    OptionValueTooLarge {
        value: BString,
    },
    /// A choice value must occur in the option's choice list.
    OptionChoiceUnknown {
        value: BString,
    },
    /// A flag value must use one of the accepted boolean spellings.
    OptionFlagInvalid {
        value: BString,
    },
    /// The requested key table does not exist.
    KeyTableUnknown {
        name: BString,
    },
    /// Removing all bindings cannot also select an individual key.
    KeyTableKeyWithAll,
    /// Removing an individual binding requires a key.
    KeyTableKeyMissing,
    /// A sourced configuration file would exceed the nesting limit.
    ConfigFileNestingLimit,
    /// Opening a startup configuration file failed.
    ConfigFileOpen {
        path: BString,
        source: io::Error,
    },
    /// A source-file pattern did not match any files; the path is the original argument.
    ConfigFilePatternUnmatched {
        path: BString,
        source: io::Error,
    },
}

/// Whether an option diagnostic's producer has an input name to quote.
#[derive(Debug)]
pub(crate) enum OptionName {
    Omitted,
    Supplied(BString),
}

impl Message for ConfigError {
    fn write_message(&self, out: &mut ByteWriter) {
        match self {
            Self::OptionInvalid {
                name,
            } => {
                out.bytes(b"invalid option: ");
                out.bytes(name);
            }
            Self::OptionUnknown {
                name,
            } => {
                out.bytes(b"unknown option");
                if let OptionName::Supplied(name) = name {
                    out.bytes(b": ");
                    out.bytes(name);
                }
            }
            Self::OptionAmbiguous {
                name,
            } => {
                out.bytes(b"ambiguous option");
                if let OptionName::Supplied(name) = name {
                    out.bytes(b": ");
                    out.bytes(name);
                }
            }
            Self::OptionDefinitionMissing => out.bytes(b"bad option name"),
            Self::OptionNotArray {
                name,
            } => {
                out.bytes(b"not an array");
                if let OptionName::Supplied(name) = name {
                    out.bytes(b": ");
                    out.bytes(name);
                }
            }
            Self::OptionAlreadySet {
                name,
            } => {
                out.bytes(b"already set: ");
                out.bytes(name);
            }
            Self::OptionValueEmpty => out.bytes(b"empty value"),
            Self::OptionArrayKeyInvalid {
                key,
            } => {
                out.bytes(b"bad array key: ");
                out.bytes(key);
            }
            Self::OptionArrayTypeInvalid => out.bytes(b"wrong array type"),
            Self::OptionShellInvalid {
                value,
            } => {
                out.bytes(b"not a suitable shell: ");
                out.bytes(value);
            }
            Self::OptionValueInvalid {
                value,
            } => {
                out.bytes(b"value is invalid: ");
                out.bytes(value);
            }
            Self::OptionValueTooSmall {
                value,
            } => {
                out.bytes(b"value is too small: ");
                out.bytes(value);
            }
            Self::OptionValueTooLarge {
                value,
            } => {
                out.bytes(b"value is too large: ");
                out.bytes(value);
            }
            Self::OptionChoiceUnknown {
                value,
            } => {
                out.bytes(b"unknown value: ");
                out.bytes(value);
            }
            Self::OptionFlagInvalid {
                value,
            } => {
                out.bytes(b"bad value: ");
                out.bytes(value);
            }
            Self::KeyTableUnknown {
                name,
            } => {
                out.bytes(b"table ");
                out.bytes(name);
                out.bytes(b" doesn't exist");
            }
            Self::KeyTableKeyWithAll => out.bytes(b"key given with -a"),
            Self::KeyTableKeyMissing => out.bytes(b"missing key"),
            Self::ConfigFileNestingLimit => out.bytes(b"too many nested files"),
            Self::ConfigFileOpen {
                path,
                source,
            } => {
                out.bytes(path);
                out.bytes(b": ");
                out.os_error(source);
            }
            Self::ConfigFilePatternUnmatched {
                path,
                source,
            } => {
                out.os_error(source);
                out.bytes(b": ");
                out.bytes(path);
            }
        }
    }
}

// ===== Kernel: colours, styles, keys, environment variables =====

/// The shared kernel's value rules.
#[derive(Debug)]
pub(crate) enum KernelError {
    /// A colour expression must parse as a valid style colour.
    ColourInvalid {
        value: BString,
    },
    /// A scalar colour option must denote a supported colour.
    ColourOptionInvalid {
        value: BString,
    },
    /// Style text must satisfy every directive's syntax and value rules.
    StyleInvalid {
        value: BString,
    },
    /// A key name is unusable for binding, or no matching binding exists.
    KeyUnknown {
        name: BString,
    },
    /// A key filter must parse as a recognized key.
    KeyInvalid {
        name: BString,
    },
    /// A scalar key option must denote a usable key.
    KeyOptionInvalid {
        value: BString,
    },
    /// An environment variable name cannot be empty.
    EnvironmentNameEmpty,
    /// An environment variable name cannot contain an equals sign.
    EnvironmentNameEquals,
    /// The requested environment variable does not exist.
    EnvironmentUnknown {
        name: BString,
    },
}

impl Message for KernelError {
    fn write_message(&self, out: &mut ByteWriter) {
        match self {
            Self::ColourInvalid {
                value,
            } => {
                out.bytes(b"invalid colour: ");
                out.bytes(value);
            }
            Self::ColourOptionInvalid {
                value,
            } => {
                out.bytes(b"bad colour: ");
                out.bytes(value);
            }
            Self::StyleInvalid {
                value,
            } => {
                out.bytes(b"invalid style: ");
                out.bytes(value);
            }
            Self::KeyUnknown {
                name,
            } => {
                out.bytes(b"unknown key: ");
                out.bytes(name);
            }
            Self::KeyInvalid {
                name,
            } => {
                out.bytes(b"invalid key: ");
                out.bytes(name);
            }
            Self::KeyOptionInvalid {
                value,
            } => {
                out.bytes(b"bad key: ");
                out.bytes(value);
            }
            Self::EnvironmentNameEmpty => out.bytes(b"empty variable name"),
            Self::EnvironmentNameEquals => out.bytes(b"variable name contains ="),
            Self::EnvironmentUnknown {
                name,
            } => {
                out.bytes(b"unknown variable: ");
                out.bytes(name);
            }
        }
    }
}

// ===== Command: syntax, arguments, targets, wait channels =====

/// The command use cases' rules.
#[derive(Debug)]
pub(crate) enum CommandError {
    /// A command failure occurred at this source location.
    SyntaxAt {
        file: BString,
        line: u32,
        cause: Box<Error>,
    },
    /// The source does not fit the command grammar.
    SyntaxInvalid,
    /// The parser's bounded grammar stack is exhausted.
    SyntaxMemoryExhausted,
    /// An octal escape is not three octal digits in the byte range.
    SyntaxOctalEscapeInvalid,
    /// A Unicode escape has invalid digits or an unencodable code point.
    SyntaxUnicodeEscapeInvalid {
        escape: u8,
    },
    /// A braced environment variable has an invalid name.
    SyntaxEnvironmentInvalid,
    /// An environment variable exceeds the parser's name or assignment limit.
    SyntaxEnvironmentTooLong,
    /// A tilde-expanded account name exceeds the parser's limit.
    SyntaxUserTooLong,
    /// The command words do not begin with a command name.
    SyntaxCommandMissing,
    /// No registered command matches this name.
    SyntaxCommandUnknown {
        name: BString,
    },
    /// More than one registered command matches this prefix; candidates are NUL-separated raw names.
    SyntaxCommandAmbiguous {
        name: BString,
        candidates: BString,
    },
    /// This command's argument specification refused its arguments.
    ArgumentsCommand {
        name: BString,
        cause: Box<Error>,
    },
    /// The command requires its usage specification to be shown.
    ArgumentsUsage {
        name: BString,
        usage: BString,
    },
    /// The positional argument must be a string, not a command block.
    ArgumentsStringRequired {
        position: usize,
    },
    /// The positional argument must be a command block, not a string.
    ArgumentsCommandsRequired {
        position: usize,
    },
    /// A flag is not a valid flag byte.
    ArgumentsFlagInvalid {
        flag: u8,
    },
    /// The command's argument specification does not recognize this flag.
    ArgumentsFlagUnknown {
        flag: u8,
    },
    /// A flag requiring an argument has no value.
    ArgumentsFlagArgumentMissing {
        flag: u8,
    },
    /// A flag's value must be a string, not a command block.
    ArgumentsFlagArgumentNotString {
        flag: u8,
    },
    /// The positional count is below the command's minimum.
    ArgumentsBelowMinimum {
        minimum: usize,
    },
    /// The positional count exceeds the command's maximum.
    ArgumentsAboveMaximum {
        maximum: usize,
    },
    /// A required positional argument is absent.
    ArgumentsMissing,
    /// The use case does not accept these additional arguments.
    ArgumentsTooMany,
    /// The menu's item arguments are incomplete.
    ArgumentsNotEnough,
    /// A flag is valid only in conjunction with another flag.
    ArgumentsFlagRequires {
        flag: u8,
        required: u8,
    },
    /// Two mutually exclusive flags were used together.
    ArgumentsFlagsConflict {
        first: u8,
        second: u8,
    },
    /// A format flag and a positional format cannot both be given.
    ArgumentsFormatConflict,
    /// A grouped-session target cannot be combined with a command or window name.
    ArgumentsTargetConflict,
    /// An empty pane cannot also be given a command.
    ArgumentsEmptyPaneCommand,
    /// The supplied sort order is not supported.
    ArgumentsSortOrderInvalid,
    /// A control size argument has an invalid shape.
    ArgumentsSizeInvalid,
    /// A control size falls outside the supported window dimensions.
    ArgumentsSizeOutOfRange,
    /// The pane position name is not recognized.
    ArgumentsPositionUnknown {
        position: BString,
    },
    /// A numeric argument is missing, valueless, invalid or outside its range.
    ArgumentsNumber {
        argument: NumberArgument,
        refusal: NumberRefusal,
    },
    /// A flag that unsets or clears a value cannot also specify one.
    ArgumentsValueWithFlag {
        flag: u8,
    },
    /// A value is required when neither clearing nor unsetting.
    ArgumentsValueMissing,
    /// Setting a buffer without `-a`/`-n` handling requires exactly one data argument.
    ArgumentsDataMissing,
    /// The access command requires a user or group argument.
    ArgumentsUserOrGroupMissing,
    /// Selecting the requested pane size or position was refused.
    ArgumentsSizeOrPosition {
        cause: Box<Error>,
    },
    /// The layout refused the requested pane size.
    ArgumentsSizeRefused {
        cause: Box<Error>,
    },
    /// The layout refused the requested pane adjustment.
    ArgumentsAdjustmentRefused {
        cause: Box<Error>,
    },
    /// A run-shell delay is not a valid floating-point value.
    ArgumentsDelayInvalid {
        value: BString,
    },
    /// The named target lookup found no object.
    TargetMissing,
    /// The named target lookup matched more than one object.
    TargetAmbiguous,
    /// The target selector cannot find the named object.
    TargetNotFound {
        object: TargetObject,
        name: BString,
    },
    /// An option or environment target does not name an existing object.
    TargetUnknown {
        object: TargetObject,
        name: BString,
    },
    /// A current object is required but unavailable.
    TargetCurrentMissing {
        object: TargetObject,
    },
    /// Neither the queue nor a client supplies a current target.
    TargetCurrentUnavailable,
    /// There is no marked pane to use as the target.
    TargetMarkedMissing,
    /// The mouse event does not identify a target.
    TargetMouseMissing,
    /// A window-index target cannot specify a pane.
    TargetPaneForbidden,
    /// Attaching requires at least one session.
    TargetNoSessions,
    /// The session has no last window to select.
    TargetLastWindowMissing,
    /// The session has no next window matching the selection.
    TargetNextWindowMissing,
    /// The session has no previous window matching the selection.
    TargetPreviousWindowMissing,
    /// The window has no last pane to select.
    TargetLastPaneMissing,
    /// The client has no last session to switch to.
    TargetLastSessionMissing,
    /// No session matches the client's next-session selection.
    TargetNextSessionMissing,
    /// No session matches the client's previous-session selection.
    TargetPreviousSessionMissing,
    /// Waiting on a channel or event requires a client.
    WaitChannelWaitUnavailable,
    /// Locking a channel requires a client.
    WaitChannelLockUnavailable,
    /// A channel must be locked before it can be unlocked.
    WaitChannelNotLocked {
        name: BString,
    },
    /// The event has no waiter with this client name.
    WaitChannelWaiterMissing {
        name: BString,
    },
}

/// The numeric argument whose value is refused, independent of the command using it.
#[derive(Debug)]
pub(crate) enum NumberArgument {
    Adjustment,
    Width,
    Height,
    Position,
    Offset,
    ZIndex,
    RepeatCount,
    Delay,
    StartingChoice,
}

impl Message for NumberArgument {
    fn write_message(&self, out: &mut ByteWriter) {
        out.bytes(match self {
            Self::Adjustment => b"adjustment",
            Self::Width => b"width",
            Self::Height => b"height",
            Self::Position => b"position",
            Self::Offset => b"offset",
            Self::ZIndex => b"z-index",
            Self::RepeatCount => b"repeat count",
            Self::Delay => b"delay",
            Self::StartingChoice => b"starting choice",
        });
    }
}

/// Every reason the number and percentage argument parsers can report.
#[derive(Debug)]
pub(crate) enum NumberRefusal {
    Missing,
    Empty,
    Invalid,
    TooSmall,
    TooLarge,
}

impl Message for NumberRefusal {
    fn write_message(&self, out: &mut ByteWriter) {
        out.bytes(match self {
            Self::Missing => b"missing",
            Self::Empty => b"empty",
            Self::Invalid => b"invalid",
            Self::TooSmall => b"too small",
            Self::TooLarge => b"too large",
        });
    }
}

/// The object named by a command target, not a lookup implementation's type.
#[derive(Debug)]
pub(crate) enum TargetObject {
    Session,
    Window,
    Pane,
    Client,
}

impl Message for TargetObject {
    fn write_message(&self, out: &mut ByteWriter) {
        out.bytes(match self {
            Self::Session => b"session",
            Self::Window => b"window",
            Self::Pane => b"pane",
            Self::Client => b"client",
        });
    }
}

impl Message for CommandError {
    fn write_message(&self, out: &mut ByteWriter) {
        match self {
            Self::SyntaxAt {
                file,
                line,
                cause,
            } => {
                out.bytes(file);
                write!(out, ":{line}: ");
                cause.write_message(out);
            }
            Self::SyntaxInvalid => out.bytes(b"syntax error"),
            Self::SyntaxMemoryExhausted => out.bytes(b"memory exhausted"),
            Self::SyntaxOctalEscapeInvalid => out.bytes(b"invalid octal escape"),
            Self::SyntaxUnicodeEscapeInvalid {
                escape,
            } => {
                out.bytes(b"invalid \\");
                out.bytes(&[*escape]);
                out.bytes(b" argument");
            }
            Self::SyntaxEnvironmentInvalid => out.bytes(b"invalid environment variable"),
            Self::SyntaxEnvironmentTooLong => out.bytes(b"environment variable is too long"),
            Self::SyntaxUserTooLong => out.bytes(b"user name is too long"),
            Self::SyntaxCommandMissing => out.bytes(b"no command"),
            Self::SyntaxCommandUnknown {
                name,
            } => {
                out.bytes(b"unknown command: ");
                out.bytes(name);
            }
            Self::SyntaxCommandAmbiguous {
                name,
                candidates,
            } => {
                out.bytes(b"ambiguous command: ");
                out.bytes(name);
                out.bytes(b", could be: ");
                for (index, candidate) in candidates
                    .split(|&byte| byte == 0)
                    .enumerate()
                {
                    if index != 0 {
                        out.bytes(b", ");
                    }
                    out.bytes(candidate);
                }
            }
            Self::ArgumentsCommand {
                name,
                cause,
            } => {
                out.bytes(b"command ");
                out.bytes(name);
                out.bytes(b": ");
                cause.write_message(out);
            }
            Self::ArgumentsUsage {
                name,
                usage,
            } => {
                out.bytes(b"usage: ");
                out.bytes(name);
                out.bytes(b" ");
                out.bytes(usage);
            }
            Self::ArgumentsStringRequired {
                position,
            } => write!(out, "argument {position} must be \"string\""),
            Self::ArgumentsCommandsRequired {
                position,
            } => write!(out, "argument {position} must be {{ commands }}"),
            Self::ArgumentsFlagInvalid {
                flag,
            } => {
                out.bytes(b"invalid flag -");
                out.bytes(&[*flag]);
            }
            Self::ArgumentsFlagUnknown {
                flag,
            } => {
                out.bytes(b"unknown flag -");
                out.bytes(&[*flag]);
            }
            Self::ArgumentsFlagArgumentMissing {
                flag,
            } => {
                out.bytes(b"-");
                out.bytes(&[*flag]);
                out.bytes(b" expects an argument");
            }
            Self::ArgumentsFlagArgumentNotString {
                flag,
            } => {
                out.bytes(b"-");
                out.bytes(&[*flag]);
                out.bytes(b" argument must be a string");
            }
            Self::ArgumentsBelowMinimum {
                minimum,
            } => write!(out, "too few arguments (need at least {minimum})"),
            Self::ArgumentsAboveMaximum {
                maximum,
            } => write!(out, "too many arguments (need at most {maximum})"),
            Self::ArgumentsMissing => out.bytes(b"missing argument"),
            Self::ArgumentsTooMany => out.bytes(b"too many arguments"),
            Self::ArgumentsNotEnough => out.bytes(b"not enough arguments"),
            Self::ArgumentsFlagRequires {
                flag,
                required,
            } => {
                out.bytes(b"-");
                out.bytes(&[*flag]);
                out.bytes(b" only valid with -");
                out.bytes(&[*required]);
            }
            Self::ArgumentsFlagsConflict {
                first,
                second,
            } => {
                out.bytes(b"-");
                out.bytes(&[*first]);
                out.bytes(b" and -");
                out.bytes(&[*second]);
                out.bytes(b" cannot be used together");
            }
            Self::ArgumentsFormatConflict => out.bytes(b"only one of -F or argument must be given"),
            Self::ArgumentsTargetConflict => out.bytes(b"command or window name given with target"),
            Self::ArgumentsEmptyPaneCommand => out.bytes(b"command cannot be given for empty pane"),
            Self::ArgumentsSortOrderInvalid => out.bytes(b"invalid sort order"),
            Self::ArgumentsSizeInvalid => out.bytes(b"bad size argument"),
            Self::ArgumentsSizeOutOfRange => out.bytes(b"size too small or too big"),
            Self::ArgumentsPositionUnknown {
                position,
            } => {
                out.bytes(b"unknown position: ");
                out.bytes(position);
            }
            Self::ArgumentsNumber {
                argument,
                refusal,
            } => {
                argument.write_message(out);
                out.bytes(b" ");
                refusal.write_message(out);
            }
            Self::ArgumentsValueWithFlag {
                flag,
            } => {
                out.bytes(b"can't specify a value with -");
                out.bytes(&[*flag]);
            }
            Self::ArgumentsValueMissing => out.bytes(b"no value specified"),
            Self::ArgumentsDataMissing => out.bytes(b"no data specified"),
            Self::ArgumentsUserOrGroupMissing => out.bytes(b"missing user or group argument"),
            Self::ArgumentsSizeOrPosition {
                cause,
            } => {
                out.bytes(b"size or position ");
                cause.write_message(out);
            }
            Self::ArgumentsSizeRefused {
                cause,
            } => {
                out.bytes(b"size ");
                cause.write_message(out);
            }
            Self::ArgumentsAdjustmentRefused {
                cause,
            } => {
                out.bytes(b"adjustment ");
                cause.write_message(out);
            }
            Self::ArgumentsDelayInvalid {
                value,
            } => {
                out.bytes(b"invalid delay time: ");
                out.bytes(value);
            }
            Self::TargetMissing => out.bytes(b"target not found"),
            Self::TargetAmbiguous => out.bytes(b"target is ambiguous"),
            Self::TargetNotFound {
                object,
                name,
            } => {
                out.bytes(b"can't find ");
                object.write_message(out);
                out.bytes(b": ");
                out.bytes(name);
            }
            Self::TargetUnknown {
                object,
                name,
            } => {
                out.bytes(b"no such ");
                object.write_message(out);
                out.bytes(b": ");
                out.bytes(name);
            }
            Self::TargetCurrentMissing {
                object,
            } => {
                out.bytes(b"no current ");
                object.write_message(out);
            }
            Self::TargetCurrentUnavailable => out.bytes(b"no current target"),
            Self::TargetMarkedMissing => out.bytes(b"no marked target"),
            Self::TargetMouseMissing => out.bytes(b"no mouse target"),
            Self::TargetPaneForbidden => out.bytes(b"can't specify pane here"),
            Self::TargetNoSessions => out.bytes(b"no sessions"),
            Self::TargetLastWindowMissing => out.bytes(b"no last window"),
            Self::TargetNextWindowMissing => out.bytes(b"no next window"),
            Self::TargetPreviousWindowMissing => out.bytes(b"no previous window"),
            Self::TargetLastPaneMissing => out.bytes(b"no last pane"),
            Self::TargetLastSessionMissing => out.bytes(b"can't find last session"),
            Self::TargetNextSessionMissing => out.bytes(b"can't find next session"),
            Self::TargetPreviousSessionMissing => out.bytes(b"can't find previous session"),
            Self::WaitChannelWaitUnavailable => out.bytes(b"not able to wait"),
            Self::WaitChannelLockUnavailable => out.bytes(b"not able to lock"),
            Self::WaitChannelNotLocked {
                name,
            } => {
                out.bytes(b"channel ");
                out.bytes(name);
                out.bytes(b" not locked");
            }
            Self::WaitChannelWaiterMissing {
                name,
            } => {
                out.bytes(b"waiter ");
                out.bytes(name);
                out.bytes(b" not found");
            }
        }
    }
}

// ===== Server: the listening socket, access control, paste buffers =====

/// Server-wide services' rules.
#[derive(Debug)]
pub(crate) enum ServerError {
    /// No configured base directory can provide a socket path.
    SocketPathUnavailable,
    /// Creating the socket directory failed.
    SocketDirectoryCreate {
        path: BString,
        source: io::Error,
    },
    /// Reading the socket directory's metadata failed.
    SocketDirectoryRead {
        path: BString,
        source: io::Error,
    },
    /// The socket directory path names something other than a directory.
    SocketPathNotDirectory {
        path: BString,
    },
    /// The socket directory has the wrong owner or unsafe permission bits.
    SocketDirectoryPermissions {
        path: BString,
    },
    /// Creating or binding the listening socket failed, including an overlong path.
    SocketCreate {
        path: BString,
        source: io::Error,
    },
    /// The requested user or group does not exist in the account database.
    AclPrincipalUnknown {
        principal: AclPrincipalKind,
        name: BString,
    },
    /// Root and the server owner cannot have their access changed.
    AclOwnerAccess {
        name: BString,
    },
    /// The user or group is already allowed by the server ACL.
    AclPrincipalDuplicate {
        principal: AclPrincipalKind,
        name: BString,
    },
    /// The user or group is not present in the server ACL.
    AclPrincipalNotFound {
        principal: AclPrincipalKind,
        name: BString,
    },
    /// The server ACL refuses this client's access.
    AclAccessDenied,
    /// The requested paste buffer does not exist.
    PasteBufferMissing {
        lookup: PasteBufferLookup,
    },
    /// A named paste buffer cannot have an empty name.
    PasteBufferNameEmpty,
    /// A renamed paste buffer cannot have an empty new name.
    PasteBufferNewNameEmpty,
    /// The paste buffer name cannot be accepted by tmux's name-cleaning rules.
    PasteBufferNameInvalid {
        name: BString,
    },
}

/// The account namespace used when resolving an ACL principal.
#[derive(Debug)]
pub(crate) enum AclPrincipalKind {
    User,
    Group,
}

impl Message for AclPrincipalKind {
    fn write_message(&self, out: &mut ByteWriter) {
        out.bytes(match self {
            Self::User => b"user",
            Self::Group => b"group",
        });
    }
}

/// Which lookup failed; tmux distinguishes these requests in its buffer-not-found wording.
#[derive(Debug)]
pub(crate) enum PasteBufferLookup {
    Top,
    All,
    Named(BString),
    Unknown(BString),
}

impl Message for ServerError {
    fn write_message(&self, out: &mut ByteWriter) {
        match self {
            Self::SocketPathUnavailable => out.bytes(b"no suitable socket path"),
            Self::SocketDirectoryCreate {
                path,
                source,
            } => {
                out.bytes(b"couldn't create directory ");
                out.bytes(path);
                out.bytes(b" (");
                out.os_error(source);
                out.bytes(b")");
            }
            Self::SocketDirectoryRead {
                path,
                source,
            } => {
                out.bytes(b"couldn't read directory ");
                out.bytes(path);
                out.bytes(b" (");
                out.os_error(source);
                out.bytes(b")");
            }
            Self::SocketPathNotDirectory {
                path,
            } => {
                out.bytes(path);
                out.bytes(b" is not a directory");
            }
            Self::SocketDirectoryPermissions {
                path,
            } => {
                out.bytes(b"directory ");
                out.bytes(path);
                out.bytes(b" has unsafe permissions");
            }
            Self::SocketCreate {
                path,
                source,
            } => {
                out.bytes(b"error creating ");
                out.bytes(path);
                out.bytes(b" (");
                out.os_error(source);
                out.bytes(b")");
            }
            Self::AclPrincipalUnknown {
                principal,
                name,
            } => {
                out.bytes(b"unknown ");
                principal.write_message(out);
                out.bytes(b": ");
                out.bytes(name);
            }
            Self::AclOwnerAccess {
                name,
            } => {
                out.bytes(name);
                out.bytes(b" owns the server, can't change access");
            }
            Self::AclPrincipalDuplicate {
                principal,
                name,
            } => {
                principal.write_message(out);
                out.bytes(b" ");
                out.bytes(name);
                out.bytes(b" is already added");
            }
            Self::AclPrincipalNotFound {
                principal,
                name,
            } => {
                principal.write_message(out);
                out.bytes(b" ");
                out.bytes(name);
                out.bytes(b" not found");
            }
            Self::AclAccessDenied => out.bytes(b"access not allowed"),
            Self::PasteBufferMissing {
                lookup,
            } => match lookup {
                PasteBufferLookup::Top => out.bytes(b"no buffer"),
                PasteBufferLookup::All => out.bytes(b"no buffers"),
                PasteBufferLookup::Named(name) => {
                    out.bytes(b"no buffer ");
                    out.bytes(name);
                }
                PasteBufferLookup::Unknown(name) => {
                    out.bytes(b"unknown buffer: ");
                    out.bytes(name);
                }
            },
            Self::PasteBufferNameEmpty => out.bytes(b"empty buffer name"),
            Self::PasteBufferNewNameEmpty => out.bytes(b"new name is empty"),
            Self::PasteBufferNameInvalid {
                name,
            } => {
                out.bytes(b"invalid buffer name: ");
                out.bytes(name);
            }
        }
    }
}

// ===== Client: connection, client files =====

/// A client session's rules.
#[derive(Debug)]
pub(crate) enum ClientError {
    /// A read-only client cannot perform the requested operation.
    ConnectionReadOnly,
    /// The operation requires a control-mode client.
    ConnectionControlRequired,
    /// The captured data cannot be written to this client.
    ConnectionWriteUnavailable,
    /// Nesting sessions requires the caller to unset TMUX explicitly.
    ConnectionNested,
    /// No server is listening at the requested socket path.
    ConnectionServerMissing {
        path: BString,
    },
    /// Connecting to the server socket failed.
    ConnectionConnect {
        path: BString,
        source: io::Error,
    },
    /// The command exceeds the client protocol's size limit.
    ConnectionCommandTooLong,
    /// Sending the command to the server failed.
    ConnectionCommandSend,
    /// Client and server use different protocol versions.
    ConnectionProtocolMismatch {
        client: u32,
        server: u32,
    },
    /// The server protocol predates the messages this client supports.
    ConnectionServerTooOld,
    /// Reading terminal attributes for the control client failed.
    ConnectionTerminalAttributes {
        source: io::Error,
    },
    /// The client cannot reuse the server's terminal device.
    ConnectionTerminalInUse {
        name: BString,
    },
    /// A non-control client must identify a usable terminal.
    ConnectionTerminalRequired,
    /// The attached client lost its controlling terminal.
    ConnectionTerminalLost,
    /// The server connection closed before an expected exit.
    ConnectionServerLost,
    /// A client file message does not have the required protocol shape.
    FileMessageInvalid,
    /// A local file read or write failed at the given path.
    FileIo {
        path: BString,
        source: io::Error,
    },
}

impl Message for ClientError {
    fn write_message(&self, out: &mut ByteWriter) {
        match self {
            Self::ConnectionReadOnly => out.bytes(b"client is read-only"),
            Self::ConnectionControlRequired => out.bytes(b"not a control client"),
            Self::ConnectionWriteUnavailable => out.bytes(b"can't write to client"),
            Self::ConnectionNested => out.bytes(b"sessions should be nested with care, unset $TMUX to force"),
            Self::ConnectionServerMissing {
                path,
            } => {
                out.bytes(b"no server running on ");
                out.bytes(path);
            }
            Self::ConnectionConnect {
                path,
                source,
            } => {
                out.bytes(b"error connecting to ");
                out.bytes(path);
                out.bytes(b" (");
                out.os_error(source);
                out.bytes(b")");
            }
            Self::ConnectionCommandTooLong => out.bytes(b"command too long"),
            Self::ConnectionCommandSend => out.bytes(b"failed to send command"),
            Self::ConnectionProtocolMismatch {
                client,
                server,
            } => {
                write!(out, "protocol version mismatch (client {client}, server {server})");
            }
            Self::ConnectionServerTooOld => out.bytes(b"server version is too old for client"),
            Self::ConnectionTerminalAttributes {
                source,
            } => {
                out.bytes(b"tcgetattr failed: ");
                out.os_error(source);
            }
            Self::ConnectionTerminalInUse {
                name,
            } => {
                out.bytes(b"can't use ");
                out.bytes(name);
            }
            Self::ConnectionTerminalRequired => out.bytes(b"not a terminal"),
            Self::ConnectionTerminalLost => out.bytes(b"lost tty"),
            Self::ConnectionServerLost => out.bytes(b"server exited unexpectedly"),
            Self::FileMessageInvalid => out.bytes(b"invalid client file message"),
            Self::FileIo {
                path,
                source,
            } => {
                out.os_error(source);
                out.bytes(b": ");
                out.bytes(path);
            }
        }
    }
}

// ===== Ui: modes, menus, popups, prompts =====

/// The interface's rules.
#[derive(Debug)]
pub(crate) enum UiError {
    /// A mode command requires an active pane mode.
    ModeInactive,
    /// Removing a customize-mode environment variable requires a nonempty name without '='.
    ModeEnvironmentRemovalInvalid {
        input: BString,
    },
    /// Adding a customize-mode environment variable requires NAME=value with a nonempty name.
    ModeEnvironmentAssignmentInvalid,
    /// A customize-mode key binding requires both a key and a command.
    ModeKeyBindingIncomplete,
    /// Adding a customize-mode user option requires both @name and a value.
    ModeUserOptionIncomplete,
    /// A customize-mode user option or hook requires a name starting with '@' and no array index.
    ModeUserNameInvalid {
        hook: bool,
    },
    /// Menu border lines must name a choice in the menu-border-lines schema.
    MenuBorderLinesUnknown {
        value: BString,
    },
    /// Popup border lines must name a choice in the popup-border-lines schema.
    PopupBorderLinesUnknown {
        value: BString,
    },
    /// A new pane's border lines (`split-window -B`) must name a choice in the pane-border-lines schema.
    PaneBorderLinesUnknown {
        value: BString,
    },
    /// A command prompt requires a recognized prompt type.
    PromptTypeUnknown {
        name: BString,
    },
    /// Prompt history can only be shown or cleared for a recognized prompt type.
    PromptHistoryTypeInvalid {
        name: BString,
    },
    /// A confirmation key must be exactly one printable ASCII byte.
    PromptConfirmKeyInvalid,
}

impl Message for UiError {
    fn write_message(&self, out: &mut ByteWriter) {
        match self {
            Self::ModeInactive => out.bytes(b"not in a mode"),
            Self::ModeEnvironmentRemovalInvalid {
                input,
            } => {
                out.bytes(b"Bad environment variable: ");
                out.bytes(input);
            }
            Self::ModeEnvironmentAssignmentInvalid => out.bytes(b"Environment variable must be NAME=value"),
            Self::ModeKeyBindingIncomplete => out.bytes(b"Key binding must be key command"),
            Self::ModeUserOptionIncomplete => out.bytes(b"User option must be @name value"),
            Self::ModeUserNameInvalid {
                hook,
            } => {
                out.bytes(b"User ");
                out.bytes(if *hook { b"hook" } else { b"option" });
                out.bytes(b" name must start with @");
            }
            Self::MenuBorderLinesUnknown {
                value,
            } => {
                out.bytes(b"menu-border-lines unknown value: ");
                out.bytes(value);
            }
            Self::PopupBorderLinesUnknown {
                value,
            } => {
                out.bytes(b"popup-border-lines unknown value: ");
                out.bytes(value);
            }
            Self::PaneBorderLinesUnknown {
                value,
            } => {
                out.bytes(b"pane-border-lines unknown value: ");
                out.bytes(value);
            }
            Self::PromptTypeUnknown {
                name,
            } => {
                out.bytes(b"unknown type: ");
                out.bytes(name);
            }
            Self::PromptHistoryTypeInvalid {
                name,
            } => {
                out.bytes(b"invalid type: ");
                out.bytes(name);
            }
            Self::PromptConfirmKeyInvalid => out.bytes(b"invalid confirm key"),
        }
    }
}

// ===== Tty: terminfo, capabilities, the terminal device =====

/// A client terminal's rules.
#[derive(Debug)]
pub(crate) enum TtyError {
    /// A hardcopy or unsuitable generic terminfo entry cannot drive an interactive terminal.
    TerminfoHardcopy {
        name: BString,
    },
    /// The terminal name has no usable terminfo entry.
    TerminfoMissing {
        name: BString,
    },
    /// No terminfo database can supply the requested entry.
    TerminfoNoDatabase,
    /// The terminal's capability snapshot must support clearing the screen.
    CapabilitiesClearMissing,
    /// The terminal's capability snapshot must support moving the cursor.
    CapabilitiesCupMissing,
    /// Opening the client terminal failed for the reported reason.
    TerminalOpen {
        cause: Box<Error>,
    },
}

impl Message for TtyError {
    fn write_message(&self, out: &mut ByteWriter) {
        match self {
            Self::TerminfoHardcopy {
                name,
            } => {
                out.bytes(b"can't use hardcopy terminal: ");
                out.bytes(name);
            }
            Self::TerminfoMissing {
                name,
            } => {
                out.bytes(b"missing or unsuitable terminal: ");
                out.bytes(name);
            }
            Self::TerminfoNoDatabase => out.bytes(b"can't find terminfo database"),
            Self::CapabilitiesClearMissing => out.bytes(b"terminal does not support clear"),
            Self::CapabilitiesCupMissing => out.bytes(b"terminal does not support cup"),
            Self::TerminalOpen {
                cause,
            } => {
                out.bytes(b"open terminal failed: ");
                cause.write_message(out);
            }
        }
    }
}

// ===== Control: control-mode subscriptions =====

/// Control mode's rules.
#[derive(Debug)]
pub(crate) enum ControlError {
    /// A subscription does not have the required name, target and format structure.
    SubscriptionInvalid {
        subscription: BString,
    },
}

impl Message for ControlError {
    fn write_message(&self, out: &mut ByteWriter) {
        match self {
            Self::SubscriptionInvalid {
                subscription,
            } => {
                out.bytes(b"invalid subscription: ");
                out.bytes(subscription);
            }
        }
    }
}

// ===== Events: hooks, monitors =====

/// Events' rules. Every rule is about a hook, so the kinds carry no aggregate prefix.
#[derive(Debug)]
pub(crate) enum EventsError {
    /// A monitor hook name must use the custom-event prefix.
    MonitorNamePrefix,
    /// An explicitly emitted event name must use the custom-event prefix.
    EventNamePrefix,
    /// A hook event name is neither custom nor a known built-in event.
    EventInvalid {
        name: BString,
    },
}

impl Message for EventsError {
    fn write_message(&self, out: &mut ByteWriter) {
        match self {
            Self::MonitorNamePrefix => out.bytes(b"monitor hook name must start with @"),
            Self::EventNamePrefix => out.bytes(b"event name must start with @"),
            Self::EventInvalid {
                name,
            } => {
                out.bytes(b"invalid event: ");
                out.bytes(name);
            }
        }
    }
}

// ===== Format: expressions, JSON =====

/// The format language's rules.
#[derive(Debug)]
pub(crate) enum FormatError {
    /// A format replacement expression does not satisfy the language's syntax or value rules.
    ExpressionInvalid,
    /// A JSON document must contain input before its first NUL byte.
    JsonInputEmpty,
    /// The JSON document's root must be an object.
    JsonObjectExpected {
        token: BString,
    },
    /// No tokens may follow the JSON document's root object.
    JsonTrailingData {
        token: BString,
    },
    /// JSON object nesting must not exceed the parser's depth limit.
    JsonDepthExceeded {
        token: BString,
    },
    /// An object must not contain the same JSON key twice.
    JsonKeyDuplicate {
        token: BString,
    },
    /// A JSON object key must be followed by a colon.
    JsonColonMissing {
        token: BString,
    },
    /// A JSON object value must start with a string, scalar, object or array token.
    JsonObjectValueInvalid {
        token: BString,
    },
    /// JSON object members must be separated by commas with no trailing comma.
    JsonObjectInvalid {
        token: BString,
    },
    /// A member of a tmux JSON array must be an object.
    JsonArrayMemberInvalid {
        token: BString,
    },
    /// JSON array members must be separated by commas with no trailing comma.
    JsonArrayInvalid {
        token: BString,
    },
    /// A JSON key must be a nonempty value enclosed in quotes.
    JsonKeyInvalid {
        token: BString,
    },
    /// A JSON string must be a nonempty value enclosed in quotes.
    JsonStringInvalid {
        token: BString,
    },
    /// A JSON number must be a signed integer in range with no redundant leading zero.
    JsonNumberInvalid {
        token: BString,
    },
    /// A JSON boolean must be spelled true or false.
    JsonBooleanInvalid {
        token: BString,
    },
    /// A JSON token must have a valid position, terminator and string escape sequence.
    JsonTokenInvalid {
        token: BString,
    },
    /// A required JSON field must exist on an object.
    JsonFieldMissing {
        key: BString,
    },
    /// A required JSON string field must contain a string.
    JsonFieldString {
        key: BString,
    },
    /// A required JSON number field must contain a number.
    JsonFieldNumber {
        key: BString,
    },
    /// A required JSON boolean field must contain a boolean.
    JsonFieldBoolean {
        key: BString,
    },
    /// A required JSON object field must contain an object.
    JsonFieldObject {
        key: BString,
    },
    /// A required JSON array field must contain an array.
    JsonFieldArray {
        key: BString,
    },
}

impl Message for FormatError {
    fn write_message(&self, out: &mut ByteWriter) {
        let (key, rule, token): (Option<&BString>, &[u8], Option<&BString>) = match self {
            Self::ExpressionInvalid => (None, b"invalid format expression", None),
            Self::JsonInputEmpty => (None, b"empty input", None),
            Self::JsonObjectExpected {
                token,
            } => (None, b"expected object", Some(token)),
            Self::JsonTrailingData {
                token,
            } => (None, b"unexpected trailing data", Some(token)),
            Self::JsonDepthExceeded {
                token,
            } => (None, b"parse depth exceeded", Some(token)),
            Self::JsonKeyDuplicate {
                token,
            } => (None, b"duplicate key", Some(token)),
            Self::JsonColonMissing {
                token,
            } => (None, b"missing colon", Some(token)),
            Self::JsonObjectValueInvalid {
                token,
            } => (None, b"unexpected value when parsing object", Some(token)),
            Self::JsonObjectInvalid {
                token,
            } => (None, b"invalid object", Some(token)),
            Self::JsonArrayMemberInvalid {
                token,
            } => (None, b"invalid array member", Some(token)),
            Self::JsonArrayInvalid {
                token,
            } => (None, b"invalid array", Some(token)),
            Self::JsonKeyInvalid {
                token,
            } => (None, b"invalid key", Some(token)),
            Self::JsonStringInvalid {
                token,
            } => (None, b"invalid string", Some(token)),
            Self::JsonNumberInvalid {
                token,
            } => (None, b"invalid number", Some(token)),
            Self::JsonBooleanInvalid {
                token,
            } => (None, b"invalid boolean", Some(token)),
            Self::JsonTokenInvalid {
                token,
            } => (None, b"tokenization error", Some(token)),
            Self::JsonFieldMissing {
                key,
            } => (Some(key), b"not found", None),
            Self::JsonFieldString {
                key,
            } => (Some(key), b"expected a string", None),
            Self::JsonFieldNumber {
                key,
            } => (Some(key), b"expected a number", None),
            Self::JsonFieldBoolean {
                key,
            } => (Some(key), b"expected a boolean", None),
            Self::JsonFieldObject {
                key,
            } => (Some(key), b"expected an object", None),
            Self::JsonFieldArray {
                key,
            } => (Some(key), b"expected an array", None),
        };

        if let Some(key) = key {
            out.bytes(b"key \"");
            out.bytes(key);
            out.bytes(b"\" ");
        }
        out.bytes(rule);

        // Tokens hold the raw input remainder; only the diagnostic's view is limited to eight bytes.
        let Some(token) = token else {
            return;
        };
        if token.is_empty() {
            return;
        }
        out.bytes(b": ");
        out.bytes(
            &token[..token
                .len()
                .min(8)],
        );
        if token.len() > 8 {
            out.bytes(b"...");
        }
    }
}

// ===== Process: jobs, pipe-pane =====

/// Child processes' rules.
#[derive(Debug)]
pub(crate) enum ProcessError {
    /// The requested shell command could not be started as a job.
    JobNotStarted {
        command: BString,
    },
    /// The job's parent-child socket pair could not be created.
    JobSocketPair {
        source: io::Error,
    },
    /// The job's child process could not be forked.
    JobFork {
        source: io::Error,
    },
    /// Replacing a pane pipe requires ownership of the command's deferred completion.
    PipePaneCompletionUnavailable,
    /// The target pane must still exist when its deferred pipe request is committed.
    PipePaneTargetGone,
    /// The old pipe endpoint must close before its replacement can be installed.
    PipePaneEndpointClose,
    /// The pane pipe's parent-child socket pair could not be created.
    PipePaneSocketPair {
        source: io::Error,
    },
    /// The pane pipe's shell process could not be forked.
    PipePaneFork {
        source: io::Error,
    },
}

impl Message for ProcessError {
    fn write_message(&self, out: &mut ByteWriter) {
        match self {
            Self::JobNotStarted {
                command,
            } => {
                out.bytes(b"failed to run command: ");
                out.bytes(command);
            }
            Self::JobSocketPair {
                source,
            }
            | Self::PipePaneSocketPair {
                source,
            } => {
                out.bytes(b"socketpair error: ");
                out.os_error(source);
            }
            Self::JobFork {
                source,
            }
            | Self::PipePaneFork {
                source,
            } => {
                out.bytes(b"fork error: ");
                out.os_error(source);
            }
            Self::PipePaneCompletionUnavailable => {
                out.bytes(b"pipe-pane failed: command completion unavailable")
            }
            Self::PipePaneTargetGone => out.bytes(b"pipe-pane failed: target no longer exists"),
            Self::PipePaneEndpointClose => out.bytes(b"pipe-pane failed: endpoint close failed"),
        }
    }
}

// ===== Ipc: the private client/server protocol =====

/// The private protocol's rules. Every rule is a protocol rule, so the kinds carry no aggregate prefix.
#[derive(Debug)]
pub(crate) enum IpcError {
    /// An identify message must contain a terminated string or an integer of the required width.
    ClientMessageInvalid,
    /// A command message must contain its header and a terminated argument payload.
    CommandPayloadInvalid,
    /// The command message's argument payload must match its declared argument count.
    CommandArgumentsInvalid,
    /// An encoded command must fit within the protocol's message and argument-count limits.
    CommandTooLong,
    /// A command argument cannot contain the protocol's NUL separator.
    CommandArgumentNul,
    /// A command argument vector must have a valid count and enough packed words.
    CommandArgvInvalid,
}

impl Message for IpcError {
    fn write_message(&self, out: &mut ByteWriter) {
        match self {
            Self::ClientMessageInvalid => out.bytes(b"invalid client message"),
            Self::CommandPayloadInvalid => out.bytes(b"invalid command message payload"),
            Self::CommandArgumentsInvalid => out.bytes(b"invalid command message arguments"),
            Self::CommandTooLong => out.bytes(b"command message is too long"),
            Self::CommandArgumentNul => out.bytes(b"command argument contains NUL"),
            Self::CommandArgvInvalid => out.bytes(b"invalid command argument vector"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xerror::Context;

    mod shell {
        use super::*;

        /// Given an OS failure, when it becomes an error, then its category, variant and tmux text all describe it.
        #[test]
        fn category_and_message() {
            // Given
            let source = io::Error::from_raw_os_error(2);
            // When
            let error = Error::from(ProcessError::JobFork {
                source,
            });
            // Then
            assert_eq!(error.category(), Category::Process);
            assert!(matches!(error.code(), Code::Process(ProcessError::JobFork { .. })));
            assert_eq!(error.message(), b"fork error: No such file or directory");
        }

        /// Given context added while propagating, when rendered, then the report has it and the tmux text does not.
        #[test]
        fn context_only_in_report() {
            // Given
            let failed: Result<()> = Err(ProcessError::JobFork {
                source: io::Error::from_raw_os_error(13),
            }
            .into());
            // When
            let error = failed
                .context("while opening the log")
                .unwrap_err();
            // Then
            assert_eq!(error.message(), b"fork error: Permission denied");
            assert_eq!(error.to_string(), "while opening the log\nfork error: Permission denied");
        }
    }

    // ===== Mux tests =====

    mod mux {
        use super::*;

        /// Given every mux rule, when rendered, then its category is Mux and its message retains the tmux bytes.
        #[test]
        fn messages() {
            let cases: Vec<(MuxError, &[u8])> = vec![
                (
                    MuxError::SessionNameInvalid {
                        name: BString::from(&b"s\xff"[..]),
                    },
                    b"invalid session name: s\xff",
                ),
                (
                    MuxError::SessionDuplicate {
                        name: BString::from(&b"s\xff"[..]),
                    },
                    b"duplicate session: s\xff",
                ),
                (MuxError::SessionGroupedWindowMove, b"can't move window, sessions are grouped"),
                (
                    MuxError::SessionGroupNameInvalid {
                        name: BString::from(&b"g\xfe"[..]),
                    },
                    b"invalid session group name: g\xfe",
                ),
                (MuxError::SessionGroupWindowLink, b"sessions are grouped"),
                (
                    MuxError::WindowNameInvalid {
                        name: BString::from(&b"w\xff"[..]),
                    },
                    b"invalid window name: w\xff",
                ),
                (
                    MuxError::WindowNameAmbiguous {
                        name: BString::from(&b"w\xff"[..]),
                    },
                    b"multiple windows named w\xff",
                ),
                (MuxError::WindowModalOccupied, b"window already has a modal pane"),
                (
                    MuxError::WindowCreate {
                        cause: Box::new(
                            MuxError::WinLinkAdd {
                                index: -1,
                            }
                            .into(),
                        ),
                    },
                    b"create window failed: couldn't add window -1",
                ),
                (
                    MuxError::WindowRespawn {
                        cause: Box::new(MuxError::SpawnTargetGone.into()),
                    },
                    b"respawn window failed: target no longer exists",
                ),
                (
                    MuxError::WindowRespawn {
                        cause: Box::new(MuxError::SpawnCompletionUnavailable.into()),
                    },
                    b"respawn window failed: command completion unavailable",
                ),
                (
                    MuxError::WindowActive {
                        session: BString::from(&b"s\xff"[..]),
                        index: 3,
                    },
                    b"window s\xff:3 still active",
                ),
                (
                    MuxError::WindowClosePending {
                        session: BString::from(&b"s\xff"[..]),
                        index: 3,
                    },
                    b"window s\xff:3 close pending",
                ),
                (
                    MuxError::WindowNoPanes {
                        id: 7,
                    },
                    b"window @7 has no panes",
                ),
                (MuxError::WinLinkSingleSession, b"window only linked to one session"),
                (MuxError::WinLinkMissing, b"window is not linked to the session"),
                (MuxError::WinLinkShuffleFull, b"no free window index to shuffle up"),
                (
                    MuxError::WinLinkIndexInUse {
                        index: 3,
                        format: WinLinkIndexFormat::Label,
                    },
                    b"index in use: 3",
                ),
                (
                    MuxError::WinLinkIndexInUse {
                        index: 3,
                        format: WinLinkIndexFormat::Sentence,
                    },
                    b"index 3 in use",
                ),
                (
                    MuxError::WinLinkSameIndex {
                        index: 3,
                    },
                    b"same index: 3",
                ),
                (
                    MuxError::WinLinkAdd {
                        index: -1,
                    },
                    b"couldn't add window -1",
                ),
                (MuxError::PaneModal, b"pane is modal"),
                (MuxError::PaneModalNotFloating, b"modal pane must be floating"),
                (MuxError::PaneExited, b"target pane has exited"),
                (MuxError::PaneNotEmpty, b"pane is not empty"),
                (MuxError::PaneNotFloating, b"pane is not floating"),
                (MuxError::PaneAlreadyFloating, b"pane is already floating"),
                (MuxError::PaneSameTarget, b"source and target panes must be different"),
                (
                    MuxError::PaneFloatingSwap {
                        down: true,
                    },
                    b"cannot swap down on floating pane",
                ),
                (
                    MuxError::PaneFloatingSwap {
                        down: false,
                    },
                    b"cannot swap up on floating pane",
                ),
                (MuxError::PaneFloatingSplit, b"can't split a floating pane"),
                (MuxError::PaneNoActive, b"no active pane to kill"),
                (
                    MuxError::PaneCreate {
                        cause: Box::new(
                            MuxError::SpawnFork {
                                source: io::Error::from_raw_os_error(13),
                            }
                            .into(),
                        ),
                    },
                    b"create pane failed: fork failed: Permission denied",
                ),
                (
                    MuxError::PaneRespawn {
                        cause: Box::new(MuxError::SpawnTargetGone.into()),
                    },
                    b"respawn pane failed: target no longer exists",
                ),
                (
                    MuxError::PaneRespawn {
                        cause: Box::new(MuxError::SpawnCompletionUnavailable.into()),
                    },
                    b"respawn pane failed: command completion unavailable",
                ),
                (
                    MuxError::PaneActive {
                        session: BString::from(&b"s\xff"[..]),
                        window_index: 3,
                        pane_index: 2,
                    },
                    b"pane s\xff:3.2 still active",
                ),
                (
                    MuxError::PaneClosePending {
                        session: BString::from(&b"s\xff"[..]),
                        window_index: 3,
                        pane_index: 0,
                    },
                    b"pane s\xff:3.0 close pending",
                ),
                (MuxError::LayoutFloatZoomed, b"can't float a pane while window is zoomed"),
                (MuxError::LayoutTileZoomed, b"can't tile a pane while window is zoomed"),
                (
                    MuxError::LayoutFloat {
                        cause: Box::new(MuxError::LayoutFloatingWidthOutOfRange.into()),
                    },
                    b"failed to float pane: invalid width",
                ),
                (MuxError::LayoutFloatingWidthOutOfRange, b"invalid width"),
                (MuxError::LayoutFloatingHeightOutOfRange, b"invalid height"),
                (MuxError::LayoutFloatingSizeOutOfRange, b"size is too big or too small"),
                (MuxError::LayoutFloatingChangeOutOfRange, b"change is too big or too small"),
                (MuxError::LayoutNoSpace, b"no space for a new pane"),
                (
                    MuxError::LayoutTiledGeometryInvalid {
                        refusal: NumberRefusal::Invalid,
                    },
                    b"invalid tiled geometry invalid",
                ),
                (
                    MuxError::LayoutPaneCount {
                        have: 3,
                        need: 2,
                    },
                    b"have 3 panes but need 2",
                ),
                (MuxError::LayoutSizeMismatch, b"size mismatch after applying layout"),
                (MuxError::LayoutParseContextMissing, b"empty/missing layout parse context"),
                (MuxError::LayoutJsonInvalid, b"invalid layout json"),
                (
                    MuxError::LayoutCellTypeUnknown {
                        cell_type: BString::from(&b"\xff"[..]),
                    },
                    b"unknown cell type \"\xff\"",
                ),
                (
                    MuxError::LayoutCellWidthOutOfRange {
                        width: 0,
                    },
                    b"invalid width 0",
                ),
                (
                    MuxError::LayoutCellHeightOutOfRange {
                        height: 0,
                    },
                    b"invalid height 0",
                ),
                (
                    MuxError::LayoutCellXOffsetOutOfRange {
                        offset: 999999,
                    },
                    b"invalid x-offset 999999",
                ),
                (
                    MuxError::LayoutCellYOffsetOutOfRange {
                        offset: 999999,
                    },
                    b"invalid y-offset 999999",
                ),
                (MuxError::LayoutPaneChildren, b"panes cannot have children"),
                (
                    MuxError::LayoutPaneIndexOutOfRange {
                        index: -1,
                    },
                    b"invalid index -1",
                ),
                (
                    MuxError::LayoutLastPaneIndexOutOfRange {
                        index: -1,
                    },
                    b"invalid last -1",
                ),
                (
                    MuxError::LayoutFloatingZIndexOutOfRange {
                        index: -1,
                    },
                    b"invalid floating zindex -1",
                ),
                (MuxError::LayoutNodeChildren, b"nodes must have more than one child"),
                (MuxError::LayoutHeaderMalformed, b"malformed layout header"),
                (MuxError::LayoutChecksumInvalid, b"invalid layout checksum"),
                (MuxError::LayoutInvalid, b"invalid layout"),
                (MuxError::LayoutTrailingData, b"trailing data"),
                (MuxError::LayoutVersionMismatch, b"version mismatch"),
                (MuxError::LayoutMultipleActivePanes, b"more than one active pane"),
                (MuxError::LayoutNoPanes, b"no panes"),
                (MuxError::LayoutPaneIndexDuplicate, b"duplicate pane index"),
                (MuxError::LayoutPaneZIndexDuplicate, b"duplicate pane z-index"),
                (MuxError::LayoutLastPaneIndexDuplicate, b"duplicate last pane index"),
                (
                    MuxError::LayoutApply {
                        layout: BString::from(&b"bad\xff"[..]),
                        cause: Box::new(MuxError::LayoutHeaderMalformed.into()),
                    },
                    b"malformed layout header: bad\xff",
                ),
                (
                    MuxError::SpawnFork {
                        source: io::Error::from_raw_os_error(13),
                    },
                    b"fork failed: Permission denied",
                ),
                (MuxError::SpawnTargetGone, b"target no longer exists"),
                (MuxError::SpawnCompletionUnavailable, b"command completion unavailable"),
            ];
            for (kind, expected) in cases {
                let error = Error::from(kind);
                assert_eq!(error.category(), Category::Mux);
                assert_eq!(error.message(), expected, "{error:?}");
            }
        }
    }

    // ===== Emulator tests =====

    mod emulator {
        use super::*;

        /// Given every screen rule, when rendered, then its text is byte-exact and its category is Emulator.
        #[test]
        fn messages() {
            let cases: Vec<(EmulatorError, &[u8])> =
                vec![(EmulatorError::ScreenAlternateMissing, b"no alternate screen")];
            for (kind, text) in cases {
                let error = Error::from(kind);
                assert_eq!(error.category(), Category::Emulator);
                assert_eq!(error.message(), text, "{error:?}");
            }
        }
    }

    // ===== Config tests =====

    mod config {
        use super::*;

        /// Given every configuration rule, when rendered, then its category is Config and its tmux bytes stay exact.
        #[test]
        fn messages() {
            let cases: Vec<(ConfigError, &[u8])> = vec![
                (
                    ConfigError::OptionInvalid {
                        name: BString::from(&b"missing\xff"[..]),
                    },
                    b"invalid option: missing\xff",
                ),
                (
                    ConfigError::OptionUnknown {
                        name: OptionName::Omitted,
                    },
                    b"unknown option",
                ),
                (
                    ConfigError::OptionUnknown {
                        name: OptionName::Supplied(BString::from(&b"missing\xff"[..])),
                    },
                    b"unknown option: missing\xff",
                ),
                (
                    ConfigError::OptionAmbiguous {
                        name: OptionName::Omitted,
                    },
                    b"ambiguous option",
                ),
                (
                    ConfigError::OptionAmbiguous {
                        name: OptionName::Supplied(BString::from("status-l")),
                    },
                    b"ambiguous option: status-l",
                ),
                (ConfigError::OptionDefinitionMissing, b"bad option name"),
                (
                    ConfigError::OptionNotArray {
                        name: OptionName::Omitted,
                    },
                    b"not an array",
                ),
                (
                    ConfigError::OptionNotArray {
                        name: OptionName::Supplied(BString::from("@name[0]")),
                    },
                    b"not an array: @name[0]",
                ),
                (
                    ConfigError::OptionAlreadySet {
                        name: BString::from("@name"),
                    },
                    b"already set: @name",
                ),
                (ConfigError::OptionValueEmpty, b"empty value"),
                (
                    ConfigError::OptionArrayKeyInvalid {
                        key: BString::default(),
                    },
                    b"bad array key: ",
                ),
                (
                    ConfigError::OptionArrayKeyInvalid {
                        key: BString::from("4294967296"),
                    },
                    b"bad array key: 4294967296",
                ),
                (ConfigError::OptionArrayTypeInvalid, b"wrong array type"),
                (
                    ConfigError::OptionShellInvalid {
                        value: BString::from(&b"/missing-shell-\xff"[..]),
                    },
                    b"not a suitable shell: /missing-shell-\xff",
                ),
                (
                    ConfigError::OptionValueInvalid {
                        value: BString::from(&b"x\xff"[..]),
                    },
                    b"value is invalid: x\xff",
                ),
                (
                    ConfigError::OptionValueInvalid {
                        value: BString::from(&b"invalid\xff"[..]),
                    },
                    b"value is invalid: invalid\xff",
                ),
                (
                    ConfigError::OptionValueTooSmall {
                        value: BString::from("-1"),
                    },
                    b"value is too small: -1",
                ),
                (
                    ConfigError::OptionValueTooLarge {
                        value: BString::from("99999999999999999999"),
                    },
                    b"value is too large: 99999999999999999999",
                ),
                (
                    ConfigError::OptionChoiceUnknown {
                        value: BString::from(&b"unknown\xff"[..]),
                    },
                    b"unknown value: unknown\xff",
                ),
                (
                    ConfigError::OptionFlagInvalid {
                        value: BString::from(&b"unknown\xff"[..]),
                    },
                    b"bad value: unknown\xff",
                ),
                (
                    ConfigError::KeyTableUnknown {
                        name: BString::from(&b"missing\xff"[..]),
                    },
                    b"table missing\xff doesn't exist",
                ),
                (ConfigError::KeyTableKeyWithAll, b"key given with -a"),
                (ConfigError::KeyTableKeyMissing, b"missing key"),
                (ConfigError::ConfigFileNestingLimit, b"too many nested files"),
                (
                    ConfigError::ConfigFileOpen {
                        path: BString::from(&b"/missing-config-\xff"[..]),
                        source: io::Error::from_raw_os_error(2),
                    },
                    b"/missing-config-\xff: No such file or directory",
                ),
                (
                    ConfigError::ConfigFilePatternUnmatched {
                        path: BString::from(&b"/missing-config-parent-\xff/*.conf"[..]),
                        source: io::Error::from_raw_os_error(2),
                    },
                    b"No such file or directory: /missing-config-parent-\xff/*.conf",
                ),
            ];
            for (kind, text) in cases {
                let error = Error::from(kind);
                assert_eq!(error.category(), Category::Config);
                assert_eq!(error.message(), text, "{error:?}");
            }
        }
    }

    // ===== Kernel tests =====

    mod kernel {
        use super::*;

        /// Given every kernel rule, when rendered, then its category is Kernel and its tmux bytes stay exact.
        #[test]
        fn messages() {
            let cases: Vec<(KernelError, &[u8])> = vec![
                (
                    KernelError::ColourInvalid {
                        value: BString::from(&b"invalid\xff"[..]),
                    },
                    b"invalid colour: invalid\xff",
                ),
                (
                    KernelError::ColourOptionInvalid {
                        value: BString::from(&b"unknown\xff"[..]),
                    },
                    b"bad colour: unknown\xff",
                ),
                (
                    KernelError::StyleInvalid {
                        value: BString::from(&b"invalid\xff"[..]),
                    },
                    b"invalid style: invalid\xff",
                ),
                (
                    KernelError::KeyUnknown {
                        name: BString::from(&b"invalid\xff"[..]),
                    },
                    b"unknown key: invalid\xff",
                ),
                (
                    KernelError::KeyInvalid {
                        name: BString::from(&b"invalid\xff"[..]),
                    },
                    b"invalid key: invalid\xff",
                ),
                (
                    KernelError::KeyOptionInvalid {
                        value: BString::from(&b"unknown\xff"[..]),
                    },
                    b"bad key: unknown\xff",
                ),
                (KernelError::EnvironmentNameEmpty, b"empty variable name"),
                (KernelError::EnvironmentNameEquals, b"variable name contains ="),
                (
                    KernelError::EnvironmentUnknown {
                        name: BString::from(&b"missing\xff"[..]),
                    },
                    b"unknown variable: missing\xff",
                ),
            ];
            for (kind, text) in cases {
                let error = Error::from(kind);
                assert_eq!(error.category(), Category::Kernel);
                assert_eq!(error.message(), text, "{error:?}");
            }
        }
    }

    // ===== Command tests =====

    mod command {
        use super::*;

        /// Given every command rule, when rendered, then messages retain today's bytes and the Command category.
        #[test]
        fn messages() {
            let cases: Vec<(CommandError, &[u8])> = vec![
                (
                    CommandError::SyntaxAt {
                        file: BString::from(&b"raw\xff"[..]),
                        line: 17,
                        cause: Box::new(CommandError::SyntaxInvalid.into()),
                    },
                    b"raw\xff:17: syntax error",
                ),
                (
                    CommandError::SyntaxAt {
                        file: BString::from("head"),
                        line: u32::MAX,
                        cause: Box::new(CommandError::SyntaxInvalid.into()),
                    },
                    b"head:4294967295: syntax error",
                ),
                (CommandError::SyntaxInvalid, b"syntax error"),
                (CommandError::SyntaxMemoryExhausted, b"memory exhausted"),
                (CommandError::SyntaxOctalEscapeInvalid, b"invalid octal escape"),
                (
                    CommandError::SyntaxUnicodeEscapeInvalid {
                        escape: b'u',
                    },
                    b"invalid \\u argument",
                ),
                (
                    CommandError::SyntaxUnicodeEscapeInvalid {
                        escape: b'U',
                    },
                    b"invalid \\U argument",
                ),
                (CommandError::SyntaxEnvironmentInvalid, b"invalid environment variable"),
                (CommandError::SyntaxEnvironmentTooLong, b"environment variable is too long"),
                (CommandError::SyntaxUserTooLong, b"user name is too long"),
                (CommandError::SyntaxCommandMissing, b"no command"),
                (
                    CommandError::SyntaxCommandUnknown {
                        name: BString::from(&b"missing-\xff"[..]),
                    },
                    b"unknown command: missing-\xff",
                ),
                (
                    CommandError::SyntaxCommandAmbiguous {
                        name: BString::from("list-c"),
                        candidates: BString::from(&b"list-clients\0list-commands"[..]),
                    },
                    b"ambiguous command: list-c, could be: list-clients, list-commands",
                ),
                (
                    CommandError::SyntaxCommandAmbiguous {
                        name: BString::from(&b"x\xff"[..]),
                        candidates: BString::from(&b"x\xff-one\0x\xff-two"[..]),
                    },
                    b"ambiguous command: x\xff, could be: x\xff-one, x\xff-two",
                ),
                (
                    CommandError::ArgumentsCommand {
                        name: BString::from("wait-for"),
                        cause: Box::new(
                            CommandError::ArgumentsBelowMinimum {
                                minimum: 1,
                            }
                            .into(),
                        ),
                    },
                    b"command wait-for: too few arguments (need at least 1)",
                ),
                (
                    CommandError::ArgumentsUsage {
                        name: BString::from("wait-for"),
                        usage: BString::from("[-ELSUlv] [-F format] [-w waiter] name"),
                    },
                    b"usage: wait-for [-ELSUlv] [-F format] [-w waiter] name",
                ),
                (
                    CommandError::ArgumentsStringRequired {
                        position: 3,
                    },
                    b"argument 3 must be \"string\"",
                ),
                (
                    CommandError::ArgumentsCommandsRequired {
                        position: 2,
                    },
                    b"argument 2 must be { commands }",
                ),
                (
                    CommandError::ArgumentsFlagInvalid {
                        flag: 0xff,
                    },
                    b"invalid flag -\xff",
                ),
                (
                    CommandError::ArgumentsFlagUnknown {
                        flag: b'Q',
                    },
                    b"unknown flag -Q",
                ),
                (
                    CommandError::ArgumentsFlagArgumentMissing {
                        flag: b'd',
                    },
                    b"-d expects an argument",
                ),
                (
                    CommandError::ArgumentsFlagArgumentNotString {
                        flag: b'd',
                    },
                    b"-d argument must be a string",
                ),
                (
                    CommandError::ArgumentsBelowMinimum {
                        minimum: 1,
                    },
                    b"too few arguments (need at least 1)",
                ),
                (
                    CommandError::ArgumentsAboveMaximum {
                        maximum: 1,
                    },
                    b"too many arguments (need at most 1)",
                ),
                (CommandError::ArgumentsMissing, b"missing argument"),
                (CommandError::ArgumentsTooMany, b"too many arguments"),
                (CommandError::ArgumentsNotEnough, b"not enough arguments"),
                (
                    CommandError::ArgumentsFlagRequires {
                        flag: b'f',
                        required: b'a',
                    },
                    b"-f only valid with -a",
                ),
                (
                    CommandError::ArgumentsFlagsConflict {
                        first: b'a',
                        second: b'd',
                    },
                    b"-a and -d cannot be used together",
                ),
                (
                    CommandError::ArgumentsFlagsConflict {
                        first: b'r',
                        second: b'w',
                    },
                    b"-r and -w cannot be used together",
                ),
                (CommandError::ArgumentsFormatConflict, b"only one of -F or argument must be given"),
                (CommandError::ArgumentsTargetConflict, b"command or window name given with target"),
                (CommandError::ArgumentsEmptyPaneCommand, b"command cannot be given for empty pane"),
                (CommandError::ArgumentsSortOrderInvalid, b"invalid sort order"),
                (CommandError::ArgumentsSizeInvalid, b"bad size argument"),
                (CommandError::ArgumentsSizeOutOfRange, b"size too small or too big"),
                (
                    CommandError::ArgumentsPositionUnknown {
                        position: BString::from(&b"unknown-\xff"[..]),
                    },
                    b"unknown position: unknown-\xff",
                ),
                (
                    CommandError::ArgumentsNumber {
                        argument: NumberArgument::Adjustment,
                        refusal: NumberRefusal::TooSmall,
                    },
                    b"adjustment too small",
                ),
                (
                    CommandError::ArgumentsNumber {
                        argument: NumberArgument::Width,
                        refusal: NumberRefusal::TooLarge,
                    },
                    b"width too large",
                ),
                (
                    CommandError::ArgumentsNumber {
                        argument: NumberArgument::Height,
                        refusal: NumberRefusal::Invalid,
                    },
                    b"height invalid",
                ),
                (
                    CommandError::ArgumentsNumber {
                        argument: NumberArgument::Position,
                        refusal: NumberRefusal::Empty,
                    },
                    b"position empty",
                ),
                (
                    CommandError::ArgumentsNumber {
                        argument: NumberArgument::Position,
                        refusal: NumberRefusal::Missing,
                    },
                    b"position missing",
                ),
                (
                    CommandError::ArgumentsNumber {
                        argument: NumberArgument::Offset,
                        refusal: NumberRefusal::Invalid,
                    },
                    b"offset invalid",
                ),
                (
                    CommandError::ArgumentsNumber {
                        argument: NumberArgument::ZIndex,
                        refusal: NumberRefusal::TooSmall,
                    },
                    b"z-index too small",
                ),
                (
                    CommandError::ArgumentsNumber {
                        argument: NumberArgument::RepeatCount,
                        refusal: NumberRefusal::TooLarge,
                    },
                    b"repeat count too large",
                ),
                (
                    CommandError::ArgumentsNumber {
                        argument: NumberArgument::Delay,
                        refusal: NumberRefusal::Missing,
                    },
                    b"delay missing",
                ),
                (
                    CommandError::ArgumentsNumber {
                        argument: NumberArgument::StartingChoice,
                        refusal: NumberRefusal::Invalid,
                    },
                    b"starting choice invalid",
                ),
                (
                    CommandError::ArgumentsValueWithFlag {
                        flag: b'u',
                    },
                    b"can't specify a value with -u",
                ),
                (
                    CommandError::ArgumentsValueWithFlag {
                        flag: b'r',
                    },
                    b"can't specify a value with -r",
                ),
                (CommandError::ArgumentsValueMissing, b"no value specified"),
                (CommandError::ArgumentsDataMissing, b"no data specified"),
                (CommandError::ArgumentsUserOrGroupMissing, b"missing user or group argument"),
                (
                    CommandError::ArgumentsSizeOrPosition {
                        cause: Box::new(
                            CommandError::ArgumentsNumber {
                                argument: NumberArgument::Position,
                                refusal: NumberRefusal::Invalid,
                            }
                            .into(),
                        ),
                    },
                    b"size or position position invalid",
                ),
                (
                    CommandError::ArgumentsSizeOrPosition {
                        cause: Box::new(
                            MuxError::LayoutTiledGeometryInvalid {
                                refusal: NumberRefusal::TooLarge,
                            }
                            .into(),
                        ),
                    },
                    b"size or position invalid tiled geometry too large",
                ),
                (
                    CommandError::ArgumentsSizeRefused {
                        cause: Box::new(MuxError::PaneNotFloating.into()),
                    },
                    b"size pane is not floating",
                ),
                (
                    CommandError::ArgumentsAdjustmentRefused {
                        cause: Box::new(MuxError::LayoutFloatingChangeOutOfRange.into()),
                    },
                    b"adjustment change is too big or too small",
                ),
                (
                    CommandError::ArgumentsDelayInvalid {
                        value: BString::from(&b"bad-\xff"[..]),
                    },
                    b"invalid delay time: bad-\xff",
                ),
                (CommandError::TargetMissing, b"target not found"),
                (CommandError::TargetAmbiguous, b"target is ambiguous"),
                (
                    CommandError::TargetNotFound {
                        object: TargetObject::Session,
                        name: BString::from(&b"s\xff"[..]),
                    },
                    b"can't find session: s\xff",
                ),
                (
                    CommandError::TargetNotFound {
                        object: TargetObject::Window,
                        name: BString::from("@9"),
                    },
                    b"can't find window: @9",
                ),
                (
                    CommandError::TargetNotFound {
                        object: TargetObject::Pane,
                        name: BString::from("%9"),
                    },
                    b"can't find pane: %9",
                ),
                (
                    CommandError::TargetNotFound {
                        object: TargetObject::Client,
                        name: BString::from(&b"c\xff"[..]),
                    },
                    b"can't find client: c\xff",
                ),
                (
                    CommandError::TargetUnknown {
                        object: TargetObject::Session,
                        name: BString::from(&b"s\xff"[..]),
                    },
                    b"no such session: s\xff",
                ),
                (
                    CommandError::TargetUnknown {
                        object: TargetObject::Window,
                        name: BString::from("@9"),
                    },
                    b"no such window: @9",
                ),
                (
                    CommandError::TargetUnknown {
                        object: TargetObject::Pane,
                        name: BString::from("%9"),
                    },
                    b"no such pane: %9",
                ),
                (
                    CommandError::TargetCurrentMissing {
                        object: TargetObject::Session,
                    },
                    b"no current session",
                ),
                (
                    CommandError::TargetCurrentMissing {
                        object: TargetObject::Window,
                    },
                    b"no current window",
                ),
                (
                    CommandError::TargetCurrentMissing {
                        object: TargetObject::Pane,
                    },
                    b"no current pane",
                ),
                (
                    CommandError::TargetCurrentMissing {
                        object: TargetObject::Client,
                    },
                    b"no current client",
                ),
                (CommandError::TargetCurrentUnavailable, b"no current target"),
                (CommandError::TargetMarkedMissing, b"no marked target"),
                (CommandError::TargetMouseMissing, b"no mouse target"),
                (CommandError::TargetPaneForbidden, b"can't specify pane here"),
                (CommandError::TargetNoSessions, b"no sessions"),
                (CommandError::TargetLastWindowMissing, b"no last window"),
                (CommandError::TargetNextWindowMissing, b"no next window"),
                (CommandError::TargetPreviousWindowMissing, b"no previous window"),
                (CommandError::TargetLastPaneMissing, b"no last pane"),
                (CommandError::TargetLastSessionMissing, b"can't find last session"),
                (CommandError::TargetNextSessionMissing, b"can't find next session"),
                (CommandError::TargetPreviousSessionMissing, b"can't find previous session"),
                (CommandError::WaitChannelWaitUnavailable, b"not able to wait"),
                (CommandError::WaitChannelLockUnavailable, b"not able to lock"),
                (
                    CommandError::WaitChannelNotLocked {
                        name: BString::from(&b"channel-\xff"[..]),
                    },
                    b"channel channel-\xff not locked",
                ),
                (
                    CommandError::WaitChannelWaiterMissing {
                        name: BString::from(&b"waiter-\xff"[..]),
                    },
                    b"waiter waiter-\xff not found",
                ),
            ];
            for (kind, expected) in cases {
                let error = Error::from(kind);
                assert_eq!(error.category(), Category::Command);
                assert_eq!(error.message(), expected, "{error:?}");
            }
        }
    }

    // ===== Server tests =====

    mod server {
        use super::*;

        /// Given every server rule, when rendered, then its category is Server and its text matches tmux bytes.
        #[test]
        fn messages() {
            let cases: Vec<(ServerError, &[u8])> = vec![
                (ServerError::SocketPathUnavailable, b"no suitable socket path"),
                (
                    ServerError::SocketDirectoryCreate {
                        path: b"/dir-\xff".into(),
                        source: io::Error::from_raw_os_error(13),
                    },
                    b"couldn't create directory /dir-\xff (Permission denied)",
                ),
                (
                    ServerError::SocketDirectoryRead {
                        path: b"/dir-\xff".into(),
                        source: io::Error::from_raw_os_error(2),
                    },
                    b"couldn't read directory /dir-\xff (No such file or directory)",
                ),
                (
                    ServerError::SocketPathNotDirectory {
                        path: b"/dir-\xff".into(),
                    },
                    b"/dir-\xff is not a directory",
                ),
                (
                    ServerError::SocketDirectoryPermissions {
                        path: b"/dir-\xff".into(),
                    },
                    b"directory /dir-\xff has unsafe permissions",
                ),
                (
                    ServerError::SocketCreate {
                        path: b"socket-\xff".into(),
                        source: io::Error::from_raw_os_error(36),
                    },
                    b"error creating socket-\xff (File name too long)",
                ),
                (
                    ServerError::AclPrincipalUnknown {
                        principal: AclPrincipalKind::User,
                        name: b"name-\xff".into(),
                    },
                    b"unknown user: name-\xff",
                ),
                (
                    ServerError::AclPrincipalUnknown {
                        principal: AclPrincipalKind::Group,
                        name: b"name-\xff".into(),
                    },
                    b"unknown group: name-\xff",
                ),
                (
                    ServerError::AclOwnerAccess {
                        name: b"root".into(),
                    },
                    b"root owns the server, can't change access",
                ),
                (
                    ServerError::AclPrincipalDuplicate {
                        principal: AclPrincipalKind::User,
                        name: b"name-\xff".into(),
                    },
                    b"user name-\xff is already added",
                ),
                (
                    ServerError::AclPrincipalDuplicate {
                        principal: AclPrincipalKind::Group,
                        name: b"name-\xff".into(),
                    },
                    b"group name-\xff is already added",
                ),
                (
                    ServerError::AclPrincipalNotFound {
                        principal: AclPrincipalKind::User,
                        name: b"name-\xff".into(),
                    },
                    b"user name-\xff not found",
                ),
                (
                    ServerError::AclPrincipalNotFound {
                        principal: AclPrincipalKind::Group,
                        name: b"name-\xff".into(),
                    },
                    b"group name-\xff not found",
                ),
                (ServerError::AclAccessDenied, b"access not allowed"),
                (
                    ServerError::PasteBufferMissing {
                        lookup: PasteBufferLookup::Top,
                    },
                    b"no buffer",
                ),
                (
                    ServerError::PasteBufferMissing {
                        lookup: PasteBufferLookup::All,
                    },
                    b"no buffers",
                ),
                (
                    ServerError::PasteBufferMissing {
                        lookup: PasteBufferLookup::Named(b"buffer-\xff".into()),
                    },
                    b"no buffer buffer-\xff",
                ),
                (
                    ServerError::PasteBufferMissing {
                        lookup: PasteBufferLookup::Unknown(b"buffer-\xff".into()),
                    },
                    b"unknown buffer: buffer-\xff",
                ),
                (ServerError::PasteBufferNameEmpty, b"empty buffer name"),
                (ServerError::PasteBufferNewNameEmpty, b"new name is empty"),
                (
                    ServerError::PasteBufferNameInvalid {
                        name: b"buffer-\xff".into(),
                    },
                    b"invalid buffer name: buffer-\xff",
                ),
            ];
            for (kind, text) in cases {
                let error = Error::from(kind);
                assert_eq!(error.category(), Category::Server);
                assert_eq!(error.message(), text, "{error:?}");
            }
        }
    }

    // ===== Client tests =====

    mod client {
        use super::*;

        /// Given every client rule, when rendered, then its category is Client and its text matches tmux bytes.
        #[test]
        fn messages() {
            let cases: Vec<(ClientError, &[u8])> = vec![
                (ClientError::ConnectionReadOnly, b"client is read-only"),
                (ClientError::ConnectionControlRequired, b"not a control client"),
                (ClientError::ConnectionWriteUnavailable, b"can't write to client"),
                (ClientError::ConnectionNested, b"sessions should be nested with care, unset $TMUX to force"),
                (
                    ClientError::ConnectionServerMissing {
                        path: b"socket-\xff".into(),
                    },
                    b"no server running on socket-\xff",
                ),
                (
                    ClientError::ConnectionConnect {
                        path: b"socket-\xff".into(),
                        source: io::Error::from_raw_os_error(13),
                    },
                    b"error connecting to socket-\xff (Permission denied)",
                ),
                (ClientError::ConnectionCommandTooLong, b"command too long"),
                (ClientError::ConnectionCommandSend, b"failed to send command"),
                (
                    ClientError::ConnectionProtocolMismatch {
                        client: 8,
                        server: 7,
                    },
                    b"protocol version mismatch (client 8, server 7)",
                ),
                (ClientError::ConnectionServerTooOld, b"server version is too old for client"),
                (
                    ClientError::ConnectionTerminalAttributes {
                        source: io::Error::from_raw_os_error(25),
                    },
                    b"tcgetattr failed: Inappropriate ioctl for device",
                ),
                (
                    ClientError::ConnectionTerminalInUse {
                        name: b"/dev/tty-\xff".into(),
                    },
                    b"can't use /dev/tty-\xff",
                ),
                (ClientError::ConnectionTerminalRequired, b"not a terminal"),
                (ClientError::ConnectionTerminalLost, b"lost tty"),
                (ClientError::ConnectionServerLost, b"server exited unexpectedly"),
                (ClientError::FileMessageInvalid, b"invalid client file message"),
                (
                    ClientError::FileIo {
                        path: b"/file-\xff".into(),
                        source: io::Error::from_raw_os_error(13),
                    },
                    b"Permission denied: /file-\xff",
                ),
            ];
            for (kind, text) in cases {
                let error = Error::from(kind);
                assert_eq!(error.category(), Category::Client);
                assert_eq!(error.message(), text, "{error:?}");
            }
        }
    }

    // ===== Ui tests =====

    mod ui {
        use super::*;

        /// Given every UI rule, when rendered, then its text preserves case and raw bytes and its category is Ui.
        #[test]
        fn messages() {
            let cases: Vec<(UiError, &[u8])> = vec![
                (UiError::ModeInactive, b"not in a mode"),
                (
                    UiError::ModeEnvironmentRemovalInvalid {
                        input: BString::from(b"-"),
                    },
                    b"Bad environment variable: -",
                ),
                (
                    UiError::ModeEnvironmentRemovalInvalid {
                        input: BString::from(&b"-\xff=x"[..]),
                    },
                    b"Bad environment variable: -\xff=x",
                ),
                (UiError::ModeEnvironmentAssignmentInvalid, b"Environment variable must be NAME=value"),
                (UiError::ModeKeyBindingIncomplete, b"Key binding must be key command"),
                (UiError::ModeUserOptionIncomplete, b"User option must be @name value"),
                (
                    UiError::ModeUserNameInvalid {
                        hook: false,
                    },
                    b"User option name must start with @",
                ),
                (
                    UiError::ModeUserNameInvalid {
                        hook: true,
                    },
                    b"User hook name must start with @",
                ),
                (
                    UiError::MenuBorderLinesUnknown {
                        value: BString::from(b"bad"),
                    },
                    b"menu-border-lines unknown value: bad",
                ),
                (
                    UiError::MenuBorderLinesUnknown {
                        value: BString::from(&b"\xff"[..]),
                    },
                    b"menu-border-lines unknown value: \xff",
                ),
                (
                    UiError::PopupBorderLinesUnknown {
                        value: BString::from(b"bad"),
                    },
                    b"popup-border-lines unknown value: bad",
                ),
                (
                    UiError::PopupBorderLinesUnknown {
                        value: BString::from(&b"\xff"[..]),
                    },
                    b"popup-border-lines unknown value: \xff",
                ),
                (
                    UiError::PaneBorderLinesUnknown {
                        value: BString::from(&b"bad\xff"[..]),
                    },
                    b"pane-border-lines unknown value: bad\xff",
                ),
                (
                    UiError::PromptTypeUnknown {
                        name: BString::from(&b"\xff"[..]),
                    },
                    b"unknown type: \xff",
                ),
                (
                    UiError::PromptHistoryTypeInvalid {
                        name: BString::from(&b"\xff"[..]),
                    },
                    b"invalid type: \xff",
                ),
                (UiError::PromptConfirmKeyInvalid, b"invalid confirm key"),
            ];
            for (kind, text) in cases {
                let error = Error::from(kind);
                assert_eq!(error.category(), Category::Ui);
                assert_eq!(error.message(), text, "{error:?}");
            }
        }
    }

    // ===== Tty tests =====

    mod tty {
        use super::*;

        /// Given every terminal rule, when rendered, then its bytes and Tty category preserve the existing report.
        #[test]
        fn messages() {
            let cases: Vec<(TtyError, &[u8])> = vec![
                (
                    TtyError::TerminfoHardcopy {
                        name: BString::from(&b"hard\xff"[..]),
                    },
                    b"can't use hardcopy terminal: hard\xff",
                ),
                (
                    TtyError::TerminfoMissing {
                        name: BString::from(&b"term\xff"[..]),
                    },
                    b"missing or unsuitable terminal: term\xff",
                ),
                (
                    TtyError::TerminfoMissing {
                        name: BString::from(&b""[..]),
                    },
                    b"missing or unsuitable terminal: ",
                ),
                (TtyError::TerminfoNoDatabase, b"can't find terminfo database"),
                (TtyError::CapabilitiesClearMissing, b"terminal does not support clear"),
                (TtyError::CapabilitiesCupMissing, b"terminal does not support cup"),
                (
                    TtyError::TerminalOpen {
                        cause: Box::new(TtyError::CapabilitiesClearMissing.into()),
                    },
                    b"open terminal failed: terminal does not support clear",
                ),
                (
                    TtyError::TerminalOpen {
                        cause: Box::new(TtyError::CapabilitiesCupMissing.into()),
                    },
                    b"open terminal failed: terminal does not support cup",
                ),
            ];
            for (kind, text) in cases {
                let error = Error::from(kind);
                assert_eq!(error.category(), Category::Tty);
                assert_eq!(error.message(), text, "{error:?}");
            }
        }
    }

    // ===== Control tests =====

    mod control {
        use super::*;

        /// Given every subscription rule, when rendered, then its raw bytes and Control category are preserved.
        #[test]
        fn messages() {
            let cases: Vec<(ControlError, &[u8])> = vec![(
                ControlError::SubscriptionInvalid {
                    subscription: BString::from(&b"bad-\xfe"[..]),
                },
                b"invalid subscription: bad-\xfe",
            )];
            for (kind, text) in cases {
                let error = Error::from(kind);
                assert_eq!(error.category(), Category::Control);
                assert_eq!(error.message(), text, "{error:?}");
            }
        }
    }

    // ===== Events tests =====

    mod events {
        use super::*;

        /// Given every hook rule, when rendered, then its raw bytes and Events category are preserved.
        #[test]
        fn messages() {
            let cases: Vec<(EventsError, &[u8])> = vec![
                (EventsError::MonitorNamePrefix, b"monitor hook name must start with @"),
                (EventsError::EventNamePrefix, b"event name must start with @"),
                (
                    EventsError::EventInvalid {
                        name: BString::from(&b"bad-\xfe"[..]),
                    },
                    b"invalid event: bad-\xfe",
                ),
            ];
            for (kind, text) in cases {
                let error = Error::from(kind);
                assert_eq!(error.category(), Category::Events);
                assert_eq!(error.message(), text, "{error:?}");
            }
        }
    }

    // ===== Format tests =====

    mod format {
        use super::*;

        /// Given every expression and JSON rule, when rendered, then its bytes and Format category are preserved.
        #[test]
        fn messages() {
            let cases: Vec<(FormatError, &[u8])> = vec![
                (FormatError::ExpressionInvalid, b"invalid format expression"),
                (FormatError::JsonInputEmpty, b"empty input"),
                (
                    FormatError::JsonObjectExpected {
                        token: BString::from("[]"),
                    },
                    b"expected object: []",
                ),
                (
                    FormatError::JsonTrailingData {
                        token: BString::from("{}"),
                    },
                    b"unexpected trailing data: {}",
                ),
                (
                    FormatError::JsonDepthExceeded {
                        token: BString::from(format!("{{}}{}", "}".repeat(200))),
                    },
                    b"parse depth exceeded: {}}}}}}}...",
                ),
                (
                    FormatError::JsonKeyDuplicate {
                        token: BString::from(":[]}"),
                    },
                    b"duplicate key: :[]}",
                ),
                (
                    FormatError::JsonColonMissing {
                        token: BString::from("{}}"),
                    },
                    b"missing colon: {}}",
                ),
                (
                    FormatError::JsonObjectValueInvalid {
                        token: BString::from("}"),
                    },
                    b"unexpected value when parsing object: }",
                ),
                (
                    FormatError::JsonObjectInvalid {
                        token: BString::from(",}"),
                    },
                    b"invalid object: ,}",
                ),
                (
                    FormatError::JsonArrayMemberInvalid {
                        token: BString::from("\"a\"]}"),
                    },
                    b"invalid array member: \"a\"]}",
                ),
                (
                    FormatError::JsonArrayInvalid {
                        token: BString::from(",]}"),
                    },
                    b"invalid array: ,]}",
                ),
                (
                    FormatError::JsonKeyInvalid {
                        token: BString::from("\"\":1}"),
                    },
                    b"invalid key: \"\":1}",
                ),
                (
                    FormatError::JsonStringInvalid {
                        token: BString::from("\"\"}"),
                    },
                    b"invalid string: \"\"}",
                ),
                (
                    FormatError::JsonNumberInvalid {
                        token: BString::from(&b"1\xff}"[..]),
                    },
                    b"invalid number: 1\xff}",
                ),
                (
                    FormatError::JsonBooleanInvalid {
                        token: BString::from("truth}"),
                    },
                    b"invalid boolean: truth}",
                ),
                (
                    FormatError::JsonTokenInvalid {
                        token: BString::from("\\x\"}"),
                    },
                    b"tokenization error: \\x\"}",
                ),
                (
                    FormatError::JsonNumberInvalid {
                        token: BString::from("9223372036854775808}"),
                    },
                    b"invalid number: 92233720...",
                ),
                (
                    FormatError::JsonFieldMissing {
                        key: BString::from(&b"\xfe"[..]),
                    },
                    b"key \"\xfe\" not found",
                ),
                (
                    FormatError::JsonFieldString {
                        key: BString::from(&b"\xff"[..]),
                    },
                    b"key \"\xff\" expected a string",
                ),
                (
                    FormatError::JsonFieldNumber {
                        key: BString::from(&b"\xff"[..]),
                    },
                    b"key \"\xff\" expected a number",
                ),
                (
                    FormatError::JsonFieldBoolean {
                        key: BString::from(&b"\xff"[..]),
                    },
                    b"key \"\xff\" expected a boolean",
                ),
                (
                    FormatError::JsonFieldObject {
                        key: BString::from(&b"\xff"[..]),
                    },
                    b"key \"\xff\" expected an object",
                ),
                (
                    FormatError::JsonFieldArray {
                        key: BString::from(&b"\xff"[..]),
                    },
                    b"key \"\xff\" expected an array",
                ),
                (
                    FormatError::JsonObjectExpected {
                        token: BString::new(Vec::new()),
                    },
                    b"expected object",
                ),
                (
                    FormatError::JsonObjectExpected {
                        token: BString::from("[]      "),
                    },
                    b"expected object: []      ",
                ),
                (
                    FormatError::JsonObjectExpected {
                        token: BString::from("[]       "),
                    },
                    b"expected object: []      ...",
                ),
            ];
            for (kind, text) in cases {
                let error = Error::from(kind);
                assert_eq!(error.category(), Category::Format);
                assert_eq!(error.message(), text, "{error:?}");
            }
        }
    }

    // ===== Process tests =====

    mod process {
        use super::*;

        /// Given every process rule, when rendered, then raw command bytes, OS reasons and the category are kept.
        #[test]
        fn messages() {
            let cases: Vec<(ProcessError, &[u8])> = vec![
                (
                    ProcessError::JobNotStarted {
                        command: BString::from(&b"echo \xff"[..]),
                    },
                    b"failed to run command: echo \xff",
                ),
                (
                    ProcessError::JobSocketPair {
                        source: io::Error::from_raw_os_error(24),
                    },
                    b"socketpair error: Too many open files",
                ),
                (
                    ProcessError::JobFork {
                        source: io::Error::from_raw_os_error(11),
                    },
                    b"fork error: Resource temporarily unavailable",
                ),
                (
                    ProcessError::PipePaneCompletionUnavailable,
                    b"pipe-pane failed: command completion unavailable",
                ),
                (ProcessError::PipePaneTargetGone, b"pipe-pane failed: target no longer exists"),
                (ProcessError::PipePaneEndpointClose, b"pipe-pane failed: endpoint close failed"),
                (
                    ProcessError::PipePaneSocketPair {
                        source: io::Error::from_raw_os_error(24),
                    },
                    b"socketpair error: Too many open files",
                ),
                (
                    ProcessError::PipePaneFork {
                        source: io::Error::from_raw_os_error(11),
                    },
                    b"fork error: Resource temporarily unavailable",
                ),
            ];
            for (kind, text) in cases {
                let error = Error::from(kind);
                assert_eq!(error.category(), Category::Process);
                assert_eq!(error.message(), text, "{error:?}");
            }
        }
    }

    // ===== Ipc tests =====

    mod ipc {
        use super::*;

        /// Given every protocol rule, when rendered, then its bytes and Ipc category preserve the existing report.
        #[test]
        fn messages() {
            let cases: Vec<(IpcError, &[u8])> = vec![
                (IpcError::ClientMessageInvalid, b"invalid client message"),
                (IpcError::CommandPayloadInvalid, b"invalid command message payload"),
                (IpcError::CommandArgumentsInvalid, b"invalid command message arguments"),
                (IpcError::CommandTooLong, b"command message is too long"),
                (IpcError::CommandArgumentNul, b"command argument contains NUL"),
                (IpcError::CommandArgvInvalid, b"invalid command argument vector"),
            ];
            for (kind, text) in cases {
                let error = Error::from(kind);
                assert_eq!(error.category(), Category::Ipc);
                assert_eq!(error.message(), text, "{error:?}");
            }
        }
    }
}
