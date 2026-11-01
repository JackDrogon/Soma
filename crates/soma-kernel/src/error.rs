//! The crate's one error type, [`Error`] = `xerror::Error<Code>`.
//!
//! Two levels, named after the domain model: a [`Code`] variant is a bounded context and its [`Category`]; the
//! context's enum lists the rules it enforces, each variant named aggregate first (`MuxError::PaneModal`,
//! `MuxError::SessionDuplicate { name }`) and carrying only data. An error stores no text: [`Message`] renders the
//! fixed tmux wording from the variant and its fields. Context messages and the backtrace are xerror's and reach only
//! the `-v` log ([`diagnostic`]).
//!
//! This module and its private error families depend on nothing but std, `bstr`, `xerror` and
//! [`ByteWriter`](crate::error::bytes::ByteWriter): fields are bytes, numbers,
//! `io::Error`, a boxed [`Error`] or small enums defined here, never a context's own types. That keeps it a
//! shared-kernel module every context depends on, and lets it move to its own bottom crate when the crate is split.

use std::{fmt, io};

use bstr::{BStr, BString};

/// Builds complete raw-byte diagnostics while preserving user input and OS error wording.
pub mod bytes;

use std::result;

use crate::error::bytes::{ByteWriter, build_bytes};

/// A failure: its context and rule ([`Code`]), the context messages added while it propagated, and the backtrace
/// sampled when it was built.
pub type Error = xerror::Error<Code>;

/// A fallible operation whose failure owns its rule, propagation contexts and optional backtrace.
pub type Result<T> = result::Result<T, Error>;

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

/// Every failure Soma reports, owning a context's data-only rule rather than a live domain object.
/// The code macro derives the matching category and conversions into the shared error shell.
#[xerror::code]
#[derive(Debug)]
pub enum Code {
    // Domain.
    /// A session, window, pane or layout rule failed; the model error supplies the displayed diagnostic.
    Mux(MuxError),
    /// A screen operation was refused; the emulation error supplies the displayed diagnostic.
    Emulator(EmulatorError),
    /// An option, key table or configuration file was rejected; the configuration error supplies the wording.
    Config(ConfigError),
    /// A shared value failed validation; the kernel error identifies the rejected colour, style, key or variable.
    Kernel(KernelError),
    // Application and presentation.
    /// Command parsing or execution failed; the command error supplies the user-visible explanation.
    Command(CommandError),
    /// A server operation failed; the server error supplies the user-visible explanation.
    Server(ServerError),
    /// A client operation failed; the client error supplies the user-visible explanation.
    Client(ClientError),
    /// An interactive display operation failed; the UI error supplies the user-visible explanation.
    Ui(UiError),
    /// Terminal setup or access failed; the TTY error supplies the user-visible explanation.
    Tty(TtyError),
    /// A control-mode operation failed; the control error supplies the user-visible explanation.
    Control(ControlError),
    /// A hook or emitted event name was rejected; the event error supplies the naming rule in the diagnostic.
    Events(EventsError),
    /// A format expression or JSON document was rejected; the format error supplies the diagnostic.
    Format(FormatError),
    // Infrastructure.
    /// A job or pane-pipe operation failed; the process error supplies the user-visible explanation.
    Process(ProcessError),
}

/// The text tmux prints for a failure: raw bytes in the fixed tmux wording, which may hold non-UTF-8 user input.
pub trait Message {
    /// Appends the complete user-visible wording, keeping raw input bytes and excluding propagation contexts.
    /// Implementations mutate only the supplied buffer, including when rendering an owned nested cause.
    fn write_message(&self, out: &mut ByteWriter);

    /// Builds an owned byte message without a terminator; any C-string truncation belongs to its eventual sink.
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

/// Keeps raw names, flags and punctuation in their declared order without a UTF-8 conversion.
fn write_message_parts(out: &mut ByteWriter, parts: &[&[u8]]) {
    for part in parts {
        out.bytes(part);
    }
}

/// A contextual prefix belongs to this message; the nested cause still omits propagation contexts.
fn write_prefixed_cause(out: &mut ByteWriter, prefix: &[u8], cause: &Error) {
    out.bytes(prefix);
    cause.write_message(out);
}

/// Only the code: the context messages are diagnostics, not part of the tmux text.
impl Message for Error {
    /// Renders only the stored context rule, so logging contexts never alter tmux's user-visible text.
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
        }
    }
}

/// The `-v` log's account of a failure: xerror's report (context messages, latest first, then the message) and the
/// backtrace when one was captured.
pub fn diagnostic(error: &Error) -> String {
    match error.backtrace() {
        Some(backtrace) => format!("{error}\n{backtrace}"),
        None => error.to_string(),
    }
}

// ===== Mux =====

/// The producer-selected index-in-use wording at the attach and spawn boundaries.
#[derive(Debug)]
pub enum WinLinkIndexFormat {
    /// Reports an occupied index as `index in use: N`, as used when attaching a window link.
    Label,
    /// Reports an occupied index as `index N in use`, as used when spawning a window.
    Sentence,
}

/// The session model's rules, with owned names and causes that outlive the failed model operation.
#[derive(Debug)]
pub enum MuxError {
    /// A session name does not satisfy the model's naming rules.
    SessionNameInvalid {
        /// Rejected session name, preserved as raw bytes after `invalid session name: `.
        name: BString,
    },
    /// A session with this name already exists.
    SessionDuplicate {
        /// Conflicting session name, preserved as raw bytes after `duplicate session: `.
        name: BString,
    },
    /// Windows cannot be moved between grouped sessions.
    SessionGroupedWindowMove,
    /// A session group name does not satisfy the model's naming rules.
    SessionGroupNameInvalid {
        /// Rejected group name, preserved as raw bytes after `invalid session group name: `.
        name: BString,
    },
    /// A window cannot be linked between members of the same session group.
    SessionGroupWindowLink,
    /// A window name does not satisfy the model's naming rules.
    WindowNameInvalid {
        /// Rejected window name, preserved as raw bytes after `invalid window name: `.
        name: BString,
    },
    /// More than one window has the requested name.
    WindowNameAmbiguous {
        /// Ambiguous lookup name, preserved as raw bytes after `multiple windows named `.
        name: BString,
    },
    /// The window already owns a modal pane.
    WindowModalOccupied,
    /// A window could not be created for the reported reason.
    WindowCreate {
        /// Underlying failure whose message follows `create window failed: ` without propagation contexts.
        cause: Box<Error>,
    },
    /// A window could not be respawned for the reported reason.
    WindowRespawn {
        /// Underlying failure whose message follows `respawn window failed: ` without propagation contexts.
        cause: Box<Error>,
    },
    /// A window still has a running pane and cannot be respawned without replacement.
    WindowActive {
        /// Raw session name identifying the window in the `still active` diagnostic.
        session: BString,
        /// Session-local window index printed after the session name, not the global window ID.
        index: i32,
    },
    /// A window's pane endpoints must finish closing before respawn.
    WindowClosePending {
        /// Raw session name identifying the window in the `close pending` diagnostic.
        session: BString,
        /// Session-local window index printed after the session name, not the global window ID.
        index: i32,
    },
    /// A layout cannot be applied to a window with no panes.
    WindowNoPanes {
        /// Global window ID, printed with the `@` prefix rather than as a session-local index.
        id: u32,
    },
    /// The window has only one session link, so unlinking is refused.
    WinLinkSingleSession,
    /// A session's requested window index is occupied.
    WinLinkIndexInUse {
        /// Occupied window-link index within the destination session.
        index: i32,
        /// Producer-selected wording for the same index conflict.
        format: WinLinkIndexFormat,
    },
    /// The destination index already links the source window.
    WinLinkSameIndex {
        /// Destination session's window-link index that already refers to the source window.
        index: i32,
    },
    /// No window link could be added at the requested index.
    WinLinkAdd {
        /// Requested window-link index included in `couldn't add window N`.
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
        /// Selects `cannot swap down` when true and `cannot swap up` when false.
        down: bool,
    },
    /// A floating pane cannot be split as a tiled pane.
    PaneFloatingSplit,
    /// There is no active pane to kill.
    PaneNoActive,
    /// A pane could not be created for the reported reason.
    PaneCreate {
        /// Underlying failure whose message follows `create pane failed: ` without propagation contexts.
        cause: Box<Error>,
    },
    /// A pane could not be respawned for the reported reason.
    PaneRespawn {
        /// Underlying failure whose message follows `respawn pane failed: ` without propagation contexts.
        cause: Box<Error>,
    },
    /// A pane still has a process and cannot be respawned without replacement.
    PaneActive {
        /// Raw session name at the start of the `session:window.pane` target in the diagnostic.
        session: BString,
        /// Window-link index within the named session, not the global window ID.
        window_index: i32,
        /// Pane index within that window, not the global pane ID.
        pane_index: u32,
    },
    /// A pane's endpoints must finish closing before respawn.
    PaneClosePending {
        /// Raw session name at the start of the `session:window.pane` target in the diagnostic.
        session: BString,
        /// Window-link index within the named session, not the global window ID.
        window_index: i32,
        /// Pane index within that window, not the global pane ID.
        pane_index: u32,
    },
    /// A zoomed window cannot float a tiled pane.
    LayoutFloatZoomed,
    /// A zoomed window cannot tile a floating pane.
    LayoutTileZoomed,
    /// Floating the pane was refused for the reported reason.
    LayoutFloat {
        /// Layout failure whose message follows `failed to float pane: ` without propagation contexts.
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
        /// Numeric parser's reason appended after `invalid tiled geometry `.
        refusal: NumberRefusal,
    },
    /// The window has more panes than the candidate layout can accommodate.
    LayoutPaneCount {
        /// Number of existing panes that the candidate layout must accommodate.
        have: u32,
        /// Number of pane cells provided by the candidate layout.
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
        /// Raw JSON `t` value quoted in the diagnostic; only `p`, `v` and `h` are accepted.
        cell_type: BString,
    },
    /// The layout cell's width is outside the permitted range.
    LayoutCellWidthOutOfRange {
        /// Rejected JSON `w` value in terminal columns, retained before narrowing to the layout's width type.
        width: i64,
    },
    /// The layout cell's height is outside the permitted range.
    LayoutCellHeightOutOfRange {
        /// Rejected JSON `h` value in terminal rows, retained before narrowing to the layout's height type.
        height: i64,
    },
    /// The layout cell's horizontal offset is outside the permitted range.
    LayoutCellXOffsetOutOfRange {
        /// Rejected signed JSON `x` offset in terminal columns.
        offset: i64,
    },
    /// The layout cell's vertical offset is outside the permitted range.
    LayoutCellYOffsetOutOfRange {
        /// Rejected signed JSON `y` offset in terminal rows.
        offset: i64,
    },
    /// A pane cell must not have children.
    LayoutPaneChildren,
    /// The layout pane index is outside the permitted range.
    LayoutPaneIndexOutOfRange {
        /// Rejected JSON `i` pane index, which must be between zero and `i32::MAX` inclusive.
        index: i64,
    },
    /// The layout's last-pane index is outside the permitted range.
    LayoutLastPaneIndexOutOfRange {
        /// Rejected JSON `l` history index, which must be between zero and `i32::MAX` inclusive.
        index: i64,
    },
    /// The floating pane's z-index is outside the permitted range.
    LayoutFloatingZIndexOutOfRange {
        /// Rejected JSON `z` stacking index, which must be nonnegative and less than `i32::MAX`.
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
        /// Original layout argument appended as raw bytes after the cause and `: `.
        layout: BString,
        /// Layout failure rendered before the original argument, without propagation contexts.
        cause: Box<Error>,
    },
    /// Creating the pane process or its PTY failed at the spawn boundary.
    SpawnFork {
        /// OS failure whose description follows `fork failed: `, without Rust's numeric errno suffix.
        source: io::Error,
    },
    /// A pending spawn request no longer has a live target.
    SpawnTargetGone,
    /// A respawn request cannot arrange command completion.
    SpawnCompletionUnavailable,
}

impl Message for MuxError {
    /// Appends tmux's model diagnostic, preserving raw names and rendering nested causes in place.
    /// Only the output buffer changes; propagation contexts and backtraces are not included.
    /// The flat wording table keeps variant selection separate from raw-byte and nested-cause assembly.
    fn write_message(&self, out: &mut ByteWriter) {
        match self {
            Self::SessionNameInvalid {
                name,
            } => write_message_parts(out, &[b"invalid session name: ", name]),
            Self::SessionDuplicate {
                name,
            } => write_message_parts(out, &[b"duplicate session: ", name]),
            Self::SessionGroupedWindowMove => out.bytes(b"can't move window, sessions are grouped"),
            Self::SessionGroupNameInvalid {
                name,
            } => write_message_parts(out, &[b"invalid session group name: ", name]),
            Self::SessionGroupWindowLink => out.bytes(b"sessions are grouped"),
            Self::WindowNameInvalid {
                name,
            } => write_message_parts(out, &[b"invalid window name: ", name]),
            Self::WindowNameAmbiguous {
                name,
            } => write_message_parts(out, &[b"multiple windows named ", name]),
            Self::WindowModalOccupied => out.bytes(b"window already has a modal pane"),
            Self::WindowCreate {
                cause,
            } => write_prefixed_cause(out, b"create window failed: ", cause),
            Self::WindowRespawn {
                cause,
            } => write_prefixed_cause(out, b"respawn window failed: ", cause),
            Self::WindowActive {
                session,
                index,
            } => {
                write_message_parts(out, &[b"window ", session]);
                write!(out, ":{index} still active");
            }
            Self::WindowClosePending {
                session,
                index,
            } => {
                write_message_parts(out, &[b"window ", session]);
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
            } => write_prefixed_cause(out, b"create pane failed: ", cause),
            Self::PaneRespawn {
                cause,
            } => write_prefixed_cause(out, b"respawn pane failed: ", cause),
            Self::PaneActive {
                session,
                window_index,
                pane_index,
            } => {
                write_message_parts(out, &[b"pane ", session]);
                write!(out, ":{window_index}.{pane_index} still active");
            }
            Self::PaneClosePending {
                session,
                window_index,
                pane_index,
            } => {
                write_message_parts(out, &[b"pane ", session]);
                write!(out, ":{window_index}.{pane_index} close pending");
            }
            Self::LayoutFloatZoomed => out.bytes(b"can't float a pane while window is zoomed"),
            Self::LayoutTileZoomed => out.bytes(b"can't tile a pane while window is zoomed"),
            Self::LayoutFloat {
                cause,
            } => write_prefixed_cause(out, b"failed to float pane: ", cause),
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
            } => write_message_parts(out, &[b"unknown cell type \"", cell_type, b"\""]),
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
                write_message_parts(out, &[b": ", layout]);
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

contexts!(MuxError);

// ===== Emulator =====

/// Terminal emulation's refused screen operations, independent of the screen's lifetime.
#[derive(Debug)]
pub enum EmulatorError {
    /// Capturing the alternate screen requires a saved alternate grid.
    ScreenAlternateMissing,
}

impl Message for EmulatorError {
    /// Appends the missing alternate-screen diagnostic without reading or changing the screen.
    fn write_message(&self, out: &mut ByteWriter) {
        match self {
            Self::ScreenAlternateMissing => out.bytes(b"no alternate screen"),
        }
    }
}

contexts!(EmulatorError);

// ===== Config =====

/// Whether an option diagnostic's producer has an input name to quote, owning its raw bytes when supplied.
#[derive(Debug)]
pub enum OptionName {
    /// The producer has no name to quote, so the diagnostic has no `: name` suffix.
    Omitted,
    /// Raw option name appended after `: `, including the separator even when the name is empty.
    Supplied(BString),
}

/// Configuration's rules, owning refused names, values and OS causes without retaining option or file state.
#[derive(Debug)]
pub enum ConfigError {
    /// The requested option name or array syntax does not resolve to an option.
    OptionInvalid {
        /// Original option argument, including any array subscript, printed after `invalid option: `.
        name: BString,
    },
    /// No option definition has the requested name.
    OptionUnknown {
        /// Optional raw option name quoted after `unknown option` when the producer supplies one.
        name: OptionName,
    },
    /// The requested prefix identifies more than one option.
    OptionAmbiguous {
        /// Optional raw option prefix quoted after `ambiguous option` when the producer supplies one.
        name: OptionName,
    },
    /// A non-user option cannot be stored without a schema definition.
    OptionDefinitionMissing,
    /// An array operation requires an array option.
    OptionNotArray {
        /// Optional raw name of the scalar option quoted after `not an array`.
        name: OptionName,
    },
    /// The option or array item is already set and replacement was refused.
    OptionAlreadySet {
        /// Raw option or array-item name printed after `already set: `.
        name: BString,
    },
    /// This option requires a value rather than an omitted argument.
    OptionValueEmpty,
    /// An array key must be nonempty and a numeric key must fit its index range.
    OptionArrayKeyInvalid {
        /// Rejected array subscript as raw bytes, printed after `bad array key: `.
        key: BString,
    },
    /// Array text assignment requires a supported array element type.
    OptionArrayTypeInvalid,
    /// The default shell must be executable and suitable for launching a pane.
    OptionShellInvalid {
        /// Rejected shell path as raw bytes, printed after `not a suitable shell: `.
        value: BString,
    },
    /// The value does not satisfy the option's pattern or numeric syntax.
    OptionValueInvalid {
        /// Rejected option text as raw bytes, printed after `value is invalid: `.
        value: BString,
    },
    /// The numeric value is below the option's minimum.
    OptionValueTooSmall {
        /// Original numeric text, not its parsed value, printed after `value is too small: `.
        value: BString,
    },
    /// The numeric value exceeds the option's maximum.
    OptionValueTooLarge {
        /// Original numeric text, not its parsed value, printed after `value is too large: `.
        value: BString,
    },
    /// A choice value must occur in the option's choice list.
    OptionChoiceUnknown {
        /// Rejected choice text as raw bytes, printed after `unknown value: `.
        value: BString,
    },
    /// A flag value must use one of the accepted boolean spellings.
    OptionFlagInvalid {
        /// Rejected boolean text as raw bytes, printed after `bad value: `.
        value: BString,
    },
    /// The requested key table does not exist.
    KeyTableUnknown {
        /// Raw key-table name embedded in `table NAME doesn't exist`.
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
        /// Raw file path printed before the separator and OS error description.
        path: BString,
        /// File-open failure whose OS description follows the path.
        source: io::Error,
    },
    /// A source-file pattern did not match any files; the path is the original argument.
    ConfigFilePatternUnmatched {
        /// Original raw source-file pattern printed after the OS error description.
        path: BString,
        /// Pattern expansion failure whose OS description precedes the original argument.
        source: io::Error,
    },
}

impl Message for ConfigError {
    /// Appends tmux's option, key-table or config-file diagnostic, preserving optional names and OS-cause order.
    /// Optional option names share one suffix rule; file errors retain their producer-selected order.
    fn write_message(&self, out: &mut ByteWriter) {
        match self {
            Self::OptionInvalid {
                name,
            } => write_message_parts(out, &[b"invalid option: ", name]),
            Self::OptionUnknown {
                name,
            } => write_option_message(out, b"unknown option", name),
            Self::OptionAmbiguous {
                name,
            } => write_option_message(out, b"ambiguous option", name),
            Self::OptionDefinitionMissing => out.bytes(b"bad option name"),
            Self::OptionNotArray {
                name,
            } => write_option_message(out, b"not an array", name),
            Self::OptionAlreadySet {
                name,
            } => write_message_parts(out, &[b"already set: ", name]),
            Self::OptionValueEmpty => out.bytes(b"empty value"),
            Self::OptionArrayKeyInvalid {
                key,
            } => write_message_parts(out, &[b"bad array key: ", key]),
            Self::OptionArrayTypeInvalid => out.bytes(b"wrong array type"),
            Self::OptionShellInvalid {
                value,
            } => write_message_parts(out, &[b"not a suitable shell: ", value]),
            Self::OptionValueInvalid {
                value,
            } => write_message_parts(out, &[b"value is invalid: ", value]),
            Self::OptionValueTooSmall {
                value,
            } => write_message_parts(out, &[b"value is too small: ", value]),
            Self::OptionValueTooLarge {
                value,
            } => write_message_parts(out, &[b"value is too large: ", value]),
            Self::OptionChoiceUnknown {
                value,
            } => write_message_parts(out, &[b"unknown value: ", value]),
            Self::OptionFlagInvalid {
                value,
            } => write_message_parts(out, &[b"bad value: ", value]),
            Self::KeyTableUnknown {
                name,
            } => write_message_parts(out, &[b"table ", name, b" doesn't exist"]),
            Self::KeyTableKeyWithAll => out.bytes(b"key given with -a"),
            Self::KeyTableKeyMissing => out.bytes(b"missing key"),
            Self::ConfigFileNestingLimit => out.bytes(b"too many nested files"),
            Self::ConfigFileOpen {
                path,
                source,
            } => {
                write_message_parts(out, &[path, b": "]);
                out.os_error(source);
            }
            Self::ConfigFilePatternUnmatched {
                path,
                source,
            } => {
                out.os_error(source);
                write_message_parts(out, &[b": ", path]);
            }
        }
    }
}

/// Omitted option names omit the separator too; a supplied empty name still includes it.
fn write_option_message(out: &mut ByteWriter, rule: &[u8], name: &OptionName) {
    out.bytes(rule);
    if let OptionName::Supplied(name) = name {
        write_message_parts(out, &[b": ", name]);
    }
}

contexts!(ConfigError);

// ===== Kernel =====

/// The shared kernel's value rules, owning invalid input rather than colour, style, key or environment objects.
#[derive(Debug)]
pub enum KernelError {
    /// A colour expression must parse as a valid style colour.
    ColourInvalid {
        /// Rejected colour expression as raw bytes, printed after `invalid colour: `.
        value: BString,
    },
    /// A scalar colour option must denote a supported colour.
    ColourOptionInvalid {
        /// Rejected colour option text as raw bytes, printed after `bad colour: `.
        value: BString,
    },
    /// Style text must satisfy every directive's syntax and value rules.
    StyleInvalid {
        /// Complete rejected style expression as raw bytes, printed after `invalid style: `.
        value: BString,
    },
    /// A key name is unusable for binding, or no matching binding exists.
    KeyUnknown {
        /// Raw key name that could not be used or found, printed after `unknown key: `.
        name: BString,
    },
    /// A key filter must parse as a recognized key.
    KeyInvalid {
        /// Rejected key filter as raw bytes, printed after `invalid key: `.
        name: BString,
    },
    /// A scalar key option must denote a usable key.
    KeyOptionInvalid {
        /// Rejected key option text as raw bytes, printed after `bad key: `.
        value: BString,
    },
    /// An environment variable name cannot be empty.
    EnvironmentNameEmpty,
    /// An environment variable name cannot contain an equals sign.
    EnvironmentNameEquals,
    /// The requested environment variable does not exist.
    EnvironmentUnknown {
        /// Raw variable name missing from the selected environment, printed after `unknown variable: `.
        name: BString,
    },
}

impl Message for KernelError {
    /// Appends the refused value's diagnostic with its original bytes, without revalidating the input.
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

contexts!(KernelError);

// ===== Command =====

/// The numeric argument whose value is refused, independent of the command using it.
#[derive(Debug)]
pub enum NumberArgument {
    /// A relative size or viewport adjustment was refused; the diagnostic starts with `adjustment`.
    Adjustment,
    /// A requested horizontal dimension was refused; the diagnostic starts with `width`.
    Width,
    /// A requested vertical dimension was refused; the diagnostic starts with `height`.
    Height,
    /// An absolute pane or split coordinate was refused; the diagnostic starts with `position`.
    Position,
    /// A relative floating-pane movement was refused; the diagnostic starts with `offset`.
    Offset,
    /// A floating pane's stacking position was refused; the diagnostic starts with `z-index`.
    ZIndex,
    /// The requested number of key repetitions was refused; the diagnostic starts with `repeat count`.
    RepeatCount,
    /// A display timeout was refused; the diagnostic starts with `delay`.
    Delay,
    /// A menu's initial selection index was refused; the diagnostic starts with `starting choice`.
    StartingChoice,
}

impl Message for NumberArgument {
    /// Appends the fixed argument label used before a numeric refusal, without quoting a supplied value.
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

/// A number or percentage parser's refusal, retaining the distinction between absent and valueless arguments.
#[derive(Debug)]
pub enum NumberRefusal {
    /// A numeric argument was absent or treated as absent by its parser; the reason is `missing`.
    Missing,
    /// A numeric argument had no value or empty text under the parser's rules; the reason is `empty`.
    Empty,
    /// The supplied text could not be parsed as a number; the reason is `invalid`.
    Invalid,
    /// The parsed number or scaled percentage fell below the permitted minimum; the reason is `too small`.
    TooSmall,
    /// The parsed number or scaled percentage exceeded the permitted maximum; the reason is `too large`.
    TooLarge,
}

impl Message for NumberRefusal {
    /// Appends the parser's fixed reason, shared by command arguments and tiled-layout geometry diagnostics.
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

/// The object named by a command target, not a lookup implementation's type or a live model reference.
#[derive(Debug)]
pub enum TargetObject {
    /// A session lookup or current-session requirement failed; the diagnostic names a `session`.
    Session,
    /// A window lookup or current-window requirement failed; the diagnostic names a `window`.
    Window,
    /// A pane lookup or current-pane requirement failed; the diagnostic names a `pane`.
    Pane,
    /// A client lookup or current-client requirement failed; the diagnostic names a `client`.
    Client,
}

impl Message for TargetObject {
    /// Appends the object noun used by target-not-found and current-target diagnostics.
    fn write_message(&self, out: &mut ByteWriter) {
        out.bytes(match self {
            Self::Session => b"session",
            Self::Window => b"window",
            Self::Pane => b"pane",
            Self::Client => b"client",
        });
    }
}

/// The command use cases' rules, owning raw input and nested causes rather than parser or target state.
#[derive(Debug)]
pub enum CommandError {
    /// A command failure occurred at this source location.
    SyntaxAt {
        /// Raw source file name placed before the line number and nested diagnostic.
        file: BString,
        /// Source line reported by the parser, printed in decimal after the file name.
        line: u32,
        /// Underlying failure whose message follows the `file:line: ` prefix.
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
        /// Escape introducer byte (`u` or `U`) printed in the rejected backslash argument.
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
        /// Unresolved command word as raw bytes, printed after `unknown command: `.
        name: BString,
    },
    /// More than one registered command matches this prefix; candidates are NUL-separated raw names.
    SyntaxCommandAmbiguous {
        /// Ambiguous command prefix as raw bytes, printed before the candidate list.
        name: BString,
        /// Matching command names in registry order, separated by NUL bytes and displayed with commas.
        candidates: BString,
    },
    /// This command's argument specification refused its arguments.
    ArgumentsCommand {
        /// Registered command name placed in the `command name: ` diagnostic prefix.
        name: BString,
        /// Argument-validation failure whose message follows the command name.
        cause: Box<Error>,
    },
    /// The command requires its usage specification to be shown.
    ArgumentsUsage {
        /// Registered command name printed immediately after `usage: `.
        name: BString,
        /// Argument syntax from the command specification, printed after its name.
        usage: BString,
    },
    /// The positional argument must be a string, not a command block.
    ArgumentsStringRequired {
        /// One-based positional argument number used in the string-kind diagnostic.
        position: usize,
    },
    /// The positional argument must be a command block, not a string.
    ArgumentsCommandsRequired {
        /// One-based positional argument number used in the command-block diagnostic.
        position: usize,
    },
    /// A flag is not a valid flag byte.
    ArgumentsFlagInvalid {
        /// Rejected raw flag byte, printed after `invalid flag -` without UTF-8 conversion.
        flag: u8,
    },
    /// The command's argument specification does not recognize this flag.
    ArgumentsFlagUnknown {
        /// Flag byte absent from the command specification, printed after `unknown flag -`.
        flag: u8,
    },
    /// A flag requiring an argument has no value.
    ArgumentsFlagArgumentMissing {
        /// Flag byte whose required argument is missing, displayed with a leading hyphen.
        flag: u8,
    },
    /// A flag's value must be a string, not a command block.
    ArgumentsFlagArgumentNotString {
        /// Flag byte supplied with a command block where a string value was required.
        flag: u8,
    },
    /// The positional count is below the command's minimum.
    ArgumentsBelowMinimum {
        /// Minimum accepted number of positional arguments, not counting flags or their values.
        minimum: usize,
    },
    /// The positional count exceeds the command's maximum.
    ArgumentsAboveMaximum {
        /// Maximum accepted number of positional arguments, not counting flags or their values.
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
        /// Supplied flag byte that cannot be used on its own.
        flag: u8,
        /// Missing companion flag byte named after `only valid with -`.
        required: u8,
    },
    /// Two mutually exclusive flags were used together.
    ArgumentsFlagsConflict {
        /// Conflicting flag byte named first in the diagnostic.
        first: u8,
        /// Conflicting flag byte named after `and -` in the diagnostic.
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
        /// Rejected pane-position text as raw bytes, printed after `unknown position: `.
        position: BString,
    },
    /// A numeric argument is missing, valueless, invalid or outside its range.
    ArgumentsNumber {
        /// Semantic role of the rejected number, providing the diagnostic's opening label.
        argument: NumberArgument,
        /// Parser refusal appended after the argument label, such as `missing` or `too large`.
        refusal: NumberRefusal,
    },
    /// A flag that unsets or clears a value cannot also specify one.
    ArgumentsValueWithFlag {
        /// Unset or clear flag byte printed after `can't specify a value with -`.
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
        /// Geometry failure whose message follows `size or position ` without losing its own label.
        cause: Box<Error>,
    },
    /// The layout refused the requested pane size.
    ArgumentsSizeRefused {
        /// Layout failure whose message follows the `size ` prefix.
        cause: Box<Error>,
    },
    /// The layout refused the requested pane adjustment.
    ArgumentsAdjustmentRefused {
        /// Layout failure whose message follows the `adjustment ` prefix.
        cause: Box<Error>,
    },
    /// A run-shell delay is not a valid floating-point value.
    ArgumentsDelayInvalid {
        /// Rejected delay text as raw bytes, printed after `invalid delay time: `.
        value: BString,
    },
    /// The named target lookup found no object.
    TargetMissing,
    /// The named target lookup matched more than one object.
    TargetAmbiguous,
    /// The target selector cannot find the named object.
    TargetNotFound {
        /// Kind of target that was not found, providing the noun after `can't find `.
        object: TargetObject,
        /// Unresolved target name or selector as raw bytes, printed after the object kind.
        name: BString,
    },
    /// An option or environment target does not name an existing object.
    TargetUnknown {
        /// Kind of target required by the option or environment operation, named after `no such `.
        object: TargetObject,
        /// Unresolved target text as raw bytes, printed after the object kind.
        name: BString,
    },
    /// A current object is required but unavailable.
    TargetCurrentMissing {
        /// Kind of absent current object, providing the noun after `no current `.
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
        /// Raw name of the channel that an unlock request found unlocked.
        name: BString,
    },
    /// The event has no waiter with this client name.
    WaitChannelWaiterMissing {
        /// Requested waiter's raw client name, printed between `waiter ` and ` not found`.
        name: BString,
    },
}

impl Message for CommandError {
    /// Appends tmux's command diagnostic, preserving raw input, candidate order and nested cause wording.
    /// Only the output buffer changes; source locations precede their cause and propagation contexts are omitted.
    /// The flat table selects wording; candidate-list traversal is isolated from the other message families.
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
            } => write_message_parts(out, &[b"invalid \\", &[*escape], b" argument"]),
            Self::SyntaxEnvironmentInvalid => out.bytes(b"invalid environment variable"),
            Self::SyntaxEnvironmentTooLong => out.bytes(b"environment variable is too long"),
            Self::SyntaxUserTooLong => out.bytes(b"user name is too long"),
            Self::SyntaxCommandMissing => out.bytes(b"no command"),
            Self::SyntaxCommandUnknown {
                name,
            } => write_message_parts(out, &[b"unknown command: ", name]),
            Self::SyntaxCommandAmbiguous {
                name,
                candidates,
            } => write_ambiguous_command(out, name, candidates),
            Self::ArgumentsCommand {
                name,
                cause,
            } => {
                write_message_parts(out, &[b"command ", name, b": "]);
                cause.write_message(out);
            }
            Self::ArgumentsUsage {
                name,
                usage,
            } => write_message_parts(out, &[b"usage: ", name, b" ", usage]),
            Self::ArgumentsStringRequired {
                position,
            } => write!(out, "argument {position} must be \"string\""),
            Self::ArgumentsCommandsRequired {
                position,
            } => write!(out, "argument {position} must be {{ commands }}"),
            Self::ArgumentsFlagInvalid {
                flag,
            } => write_message_parts(out, &[b"invalid flag -", &[*flag]]),
            Self::ArgumentsFlagUnknown {
                flag,
            } => write_message_parts(out, &[b"unknown flag -", &[*flag]]),
            Self::ArgumentsFlagArgumentMissing {
                flag,
            } => write_message_parts(out, &[b"-", &[*flag], b" expects an argument"]),
            Self::ArgumentsFlagArgumentNotString {
                flag,
            } => write_message_parts(out, &[b"-", &[*flag], b" argument must be a string"]),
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
            } => write_message_parts(out, &[b"-", &[*flag], b" only valid with -", &[*required]]),
            Self::ArgumentsFlagsConflict {
                first,
                second,
            } => {
                write_message_parts(out, &[b"-", &[*first], b" and -", &[*second], b" cannot be used together"])
            }
            Self::ArgumentsFormatConflict => out.bytes(b"only one of -F or argument must be given"),
            Self::ArgumentsTargetConflict => out.bytes(b"command or window name given with target"),
            Self::ArgumentsEmptyPaneCommand => out.bytes(b"command cannot be given for empty pane"),
            Self::ArgumentsSortOrderInvalid => out.bytes(b"invalid sort order"),
            Self::ArgumentsSizeInvalid => out.bytes(b"bad size argument"),
            Self::ArgumentsSizeOutOfRange => out.bytes(b"size too small or too big"),
            Self::ArgumentsPositionUnknown {
                position,
            } => write_message_parts(out, &[b"unknown position: ", position]),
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
            } => write_message_parts(out, &[b"can't specify a value with -", &[*flag]]),
            Self::ArgumentsValueMissing => out.bytes(b"no value specified"),
            Self::ArgumentsDataMissing => out.bytes(b"no data specified"),
            Self::ArgumentsUserOrGroupMissing => out.bytes(b"missing user or group argument"),
            Self::ArgumentsSizeOrPosition {
                cause,
            } => write_prefixed_cause(out, b"size or position ", cause),
            Self::ArgumentsSizeRefused {
                cause,
            } => write_prefixed_cause(out, b"size ", cause),
            Self::ArgumentsAdjustmentRefused {
                cause,
            } => write_prefixed_cause(out, b"adjustment ", cause),
            Self::ArgumentsDelayInvalid {
                value,
            } => write_message_parts(out, &[b"invalid delay time: ", value]),
            Self::TargetMissing => out.bytes(b"target not found"),
            Self::TargetAmbiguous => out.bytes(b"target is ambiguous"),
            Self::TargetNotFound {
                object,
                name,
            } => {
                out.bytes(b"can't find ");
                object.write_message(out);
                write_message_parts(out, &[b": ", name]);
            }
            Self::TargetUnknown {
                object,
                name,
            } => {
                out.bytes(b"no such ");
                object.write_message(out);
                write_message_parts(out, &[b": ", name]);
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
            } => write_message_parts(out, &[b"channel ", name, b" not locked"]),
            Self::WaitChannelWaiterMissing {
                name,
            } => write_message_parts(out, &[b"waiter ", name, b" not found"]),
        }
    }
}

/// Candidates are stored as NUL-separated raw names; only their displayed separator changes.
fn write_ambiguous_command(out: &mut ByteWriter, name: &[u8], candidates: &[u8]) {
    write_message_parts(out, &[b"ambiguous command: ", name, b", could be: "]);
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

contexts!(CommandError);

// ===== Server =====

/// The account namespace selected by the ACL producer, without retaining a resolved account or group.
#[derive(Debug)]
pub enum AclPrincipalKind {
    /// The ACL request resolves a user account; diagnostics identify the principal as a `user`.
    User,
    /// The ACL request resolves a group account; diagnostics identify the principal as a `group`.
    Group,
}

impl Message for AclPrincipalKind {
    /// Appends the account noun used by ACL diagnostics without resolving an account.
    fn write_message(&self, out: &mut ByteWriter) {
        out.bytes(match self {
            Self::User => b"user",
            Self::Group => b"group",
        });
    }
}

/// Which lookup failed; tmux distinguishes these requests in its buffer-not-found wording.
/// Named and unknown lookups own the raw requested name, not a buffer reference.
#[derive(Debug)]
pub enum PasteBufferLookup {
    /// A lookup of the most recent buffer found an empty stack; reports `no buffer`.
    Top,
    /// An operation over the buffer stack found it empty; reports `no buffers`.
    All,
    /// A named lookup failed; carries the raw requested name and reports `no buffer name`.
    Named(BString),
    /// Updating a named buffer failed; carries its raw name and reports `unknown buffer: name`.
    Unknown(BString),
}

/// Server-wide services' rules, owning socket paths, ACL names, buffer requests and OS causes after refusal.
#[derive(Debug)]
pub enum ServerError {
    /// No configured base directory can provide a socket path.
    SocketPathUnavailable,
    /// The configured socket base is not absolute.
    SocketDirectoryRelative {
        /// Rejected socket-base path as raw bytes, printed before `is not an absolute path`.
        path: BString,
    },
    /// The configured socket base contains a parent traversal component.
    SocketDirectoryParentTraversal {
        /// Rejected socket-base path as raw bytes, printed before `contains ..`.
        path: BString,
    },
    /// Resolving the configured socket base failed; no fallback directory is allowed.
    SocketDirectoryResolve {
        /// Socket-base path whose canonicalization failed, preserved as raw bytes.
        path: BString,
        /// Filesystem resolution error printed in parentheses after the path.
        source: io::Error,
    },
    /// Creating the socket directory failed.
    SocketDirectoryCreate {
        /// Socket-directory path that could not be created, preserved as raw bytes.
        path: BString,
        /// Directory-creation error printed in parentheses after the path.
        source: io::Error,
    },
    /// Reading the socket directory's metadata failed.
    SocketDirectoryRead {
        /// Socket-directory path whose metadata could not be read, preserved as raw bytes.
        path: BString,
        /// Metadata-read error printed in parentheses after the path.
        source: io::Error,
    },
    /// The socket directory path names something other than a directory.
    SocketPathNotDirectory {
        /// Non-directory socket path as raw bytes, printed before `is not a directory`.
        path: BString,
    },
    /// The socket directory has the wrong owner or unsafe permission bits.
    SocketDirectoryPermissions {
        /// Socket-directory path that failed ownership or permission checks, preserved as raw bytes.
        path: BString,
    },
    /// Creating or binding the listening socket failed, including an overlong path.
    SocketCreate {
        /// Full listening-socket path that could not be created, preserved as raw bytes.
        path: BString,
        /// Socket-creation or bind error printed in parentheses after the path.
        source: io::Error,
    },
    /// The requested user or group does not exist in the account database.
    AclPrincipalUnknown {
        /// Account namespace searched, selecting `unknown user` or `unknown group` wording.
        principal: AclPrincipalKind,
        /// Expanded account name that failed resolution, preserved as raw bytes.
        name: BString,
    },
    /// Root and the server owner cannot have their access changed.
    AclOwnerAccess {
        /// Resolved account name protected from ACL changes, printed before `owns the server`.
        name: BString,
    },
    /// The user or group is already allowed by the server ACL.
    AclPrincipalDuplicate {
        /// Account namespace of the existing ACL entry, providing the diagnostic's opening noun.
        principal: AclPrincipalKind,
        /// Resolved account name of the entry that is already allowed, preserved as raw bytes.
        name: BString,
    },
    /// The user or group is not present in the server ACL.
    AclPrincipalNotFound {
        /// Account namespace of the missing ACL entry, providing the diagnostic's opening noun.
        principal: AclPrincipalKind,
        /// Resolved account name absent from the ACL, preserved as raw bytes.
        name: BString,
    },
    /// The server ACL refuses this client's access.
    AclAccessDenied,
    /// The requested paste buffer does not exist.
    PasteBufferMissing {
        /// Failed lookup mode and optional raw name, selecting the command's buffer-not-found wording.
        lookup: PasteBufferLookup,
    },
    /// A named paste buffer cannot have an empty name.
    PasteBufferNameEmpty,
    /// A renamed paste buffer cannot have an empty new name.
    PasteBufferNewNameEmpty,
    /// The paste buffer name cannot be accepted by tmux's name-cleaning rules.
    PasteBufferNameInvalid {
        /// Rejected buffer name as raw bytes, printed after `invalid buffer name: `.
        name: BString,
    },
}

impl Message for ServerError {
    /// Appends tmux's server-service diagnostic, preserving path bytes, lookup wording and OS-cause placement.
    /// Socket OS failures and paste-buffer lookups each share one message shape below the wording table.
    fn write_message(&self, out: &mut ByteWriter) {
        match self {
            Self::SocketPathUnavailable => out.bytes(b"no suitable socket path"),
            Self::SocketDirectoryRelative {
                path,
            } => write_message_parts(out, &[b"socket directory ", path, b" is not an absolute path"]),
            Self::SocketDirectoryParentTraversal {
                path,
            } => write_message_parts(out, &[b"socket directory ", path, b" contains .."]),
            Self::SocketDirectoryResolve {
                path,
                source,
            } => write_socket_path_error(out, b"couldn't resolve socket directory ", path, source),
            Self::SocketDirectoryCreate {
                path,
                source,
            } => write_socket_path_error(out, b"couldn't create directory ", path, source),
            Self::SocketDirectoryRead {
                path,
                source,
            } => write_socket_path_error(out, b"couldn't read directory ", path, source),
            Self::SocketPathNotDirectory {
                path,
            } => write_message_parts(out, &[path, b" is not a directory"]),
            Self::SocketDirectoryPermissions {
                path,
            } => write_message_parts(out, &[b"directory ", path, b" has unsafe permissions"]),
            Self::SocketCreate {
                path,
                source,
            } => write_socket_path_error(out, b"error creating ", path, source),
            Self::AclPrincipalUnknown {
                principal,
                name,
            } => {
                out.bytes(b"unknown ");
                principal.write_message(out);
                write_message_parts(out, &[b": ", name]);
            }
            Self::AclOwnerAccess {
                name,
            } => write_message_parts(out, &[name, b" owns the server, can't change access"]),
            Self::AclPrincipalDuplicate {
                principal,
                name,
            } => {
                principal.write_message(out);
                write_message_parts(out, &[b" ", name, b" is already added"]);
            }
            Self::AclPrincipalNotFound {
                principal,
                name,
            } => {
                principal.write_message(out);
                write_message_parts(out, &[b" ", name, b" not found"]);
            }
            Self::AclAccessDenied => out.bytes(b"access not allowed"),
            Self::PasteBufferMissing {
                lookup,
            } => write_paste_buffer_missing(out, lookup),
            Self::PasteBufferNameEmpty => out.bytes(b"empty buffer name"),
            Self::PasteBufferNewNameEmpty => out.bytes(b"new name is empty"),
            Self::PasteBufferNameInvalid {
                name,
            } => write_message_parts(out, &[b"invalid buffer name: ", name]),
        }
    }
}

/// Socket diagnostics put the raw path before the parenthesized OS reason.
fn write_socket_path_error(out: &mut ByteWriter, operation: &[u8], path: &[u8], source: &io::Error) {
    write_message_parts(out, &[operation, path, b" ("]);
    out.os_error(source);
    out.bytes(b")");
}

/// tmux distinguishes empty stacks from failed named lookups in its paste-buffer diagnostics.
fn write_paste_buffer_missing(out: &mut ByteWriter, lookup: &PasteBufferLookup) {
    match lookup {
        PasteBufferLookup::Top => out.bytes(b"no buffer"),
        PasteBufferLookup::All => out.bytes(b"no buffers"),
        PasteBufferLookup::Named(name) => write_message_parts(out, &[b"no buffer ", name]),
        PasteBufferLookup::Unknown(name) => write_message_parts(out, &[b"unknown buffer: ", name]),
    }
}

contexts!(ServerError);

// ===== Client =====

/// A client session's rules, owning connection and file failure data without retaining the client or descriptors.
#[derive(Debug)]
pub enum ClientError {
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
        /// Requested server-socket path as raw bytes, printed after `no server running on `.
        path: BString,
    },
    /// Connecting to the server socket failed.
    ConnectionConnect {
        /// Server-socket path used by the failed connection attempt, preserved as raw bytes.
        path: BString,
        /// Connection error printed in parentheses after the socket path.
        source: io::Error,
    },
    /// The command exceeds the client protocol's size limit.
    ConnectionCommandTooLong,
    /// Sending the command to the server failed.
    ConnectionCommandSend,
    /// Client and server use different protocol versions.
    ConnectionProtocolMismatch {
        /// Local client's private-protocol version, printed as the client value in the mismatch diagnostic.
        client: u32,
        /// Remote server's private-protocol version, printed as the server value in the mismatch diagnostic.
        server: u32,
    },
    /// The server protocol predates the messages this client supports.
    ConnectionServerTooOld,
    /// A client sent a private-protocol message the server rejects (bad payload or out of sequence).
    ConnectionMessageInvalid,
    /// Reading terminal attributes for the control client failed.
    ConnectionTerminalAttributes {
        /// Terminal-attribute read error printed after `tcgetattr failed: `.
        source: io::Error,
    },
    /// The client cannot reuse the server's terminal device.
    ConnectionTerminalInUse {
        /// Refused terminal device name as raw bytes, printed after `can't use `.
        name: BString,
    },
    /// A non-control client must identify a usable terminal.
    ConnectionTerminalRequired,
    /// The attached client lost its controlling terminal.
    ConnectionTerminalLost,
    /// The server connection closed before an expected exit.
    ConnectionServerLost,
    /// A local file read or write failed at the given path.
    FileIo {
        /// File path associated with the failure, printed as raw bytes after the OS error.
        path: BString,
        /// Read or write error whose message precedes `: ` and the path.
        source: io::Error,
    },
}

impl Message for ClientError {
    /// Appends the connection or file diagnostic without retrying I/O, preserving raw names and protocol numbers.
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
            Self::ConnectionMessageInvalid => out.bytes(b"invalid client message"),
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

contexts!(ClientError);

// ===== Ui =====

/// The interface's rules, owning rejected mode, menu, popup or prompt input without retaining UI state.
#[derive(Debug)]
pub enum UiError {
    /// A mode command requires an active pane mode.
    ModeInactive,
    /// Removing a customize-mode environment variable requires a nonempty name without '='.
    ModeEnvironmentRemovalInvalid {
        /// Rejected removal input as raw bytes, printed after `Bad environment variable: `.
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
        /// Whether the rejected name belongs to a hook (`true`) rather than an option (`false`).
        hook: bool,
    },
    /// Menu border lines must name a choice in the menu-border-lines schema.
    MenuBorderLinesUnknown {
        /// Rejected border-style choice as raw bytes, printed after `menu-border-lines unknown value: `.
        value: BString,
    },
    /// A new pane's border lines (`split-window -B`) must name a choice in the pane-border-lines schema.
    PaneBorderLinesUnknown {
        /// Rejected border-style choice as raw bytes, printed after `pane-border-lines unknown value: `.
        value: BString,
    },
    /// A command prompt requires a recognized prompt type.
    PromptTypeUnknown {
        /// Rejected prompt type name as raw bytes, printed after `unknown type: `.
        name: BString,
    },
    /// Prompt history can only be shown or cleared for a recognized prompt type.
    PromptHistoryTypeInvalid {
        /// Rejected history type name as raw bytes, printed after `invalid type: `.
        name: BString,
    },
    /// A confirmation key must be exactly one printable ASCII byte.
    PromptConfirmKeyInvalid,
}

impl Message for UiError {
    /// Appends tmux's interface diagnostic, retaining its original capitalization and raw input bytes.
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

contexts!(UiError);

// ===== Tty =====

/// A client terminal's rules, owning terminal names and open failures without retaining a terminal device.
#[derive(Debug)]
pub enum TtyError {
    /// A hardcopy or unsuitable generic terminfo entry cannot drive an interactive terminal.
    TerminfoHardcopy {
        /// Rejected terminal type name as raw bytes, printed after `can't use hardcopy terminal: `.
        name: BString,
    },
    /// The terminal name has no usable terminfo entry.
    TerminfoMissing {
        /// Requested terminal type name as raw bytes, printed after `missing or unsuitable terminal: `.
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
        /// Terminal setup failure whose message follows `open terminal failed: `.
        cause: Box<Error>,
    },
}

impl Message for TtyError {
    /// Appends the terminfo, capability or open diagnostic; nested open causes use only their user-visible text.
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

contexts!(TtyError);

// ===== Control =====

/// Control mode's subscription rules, owning the refused subscription text independently of the client.
#[derive(Debug)]
pub enum ControlError {
    /// A subscription does not have the required name, target and format structure.
    SubscriptionInvalid {
        /// Complete rejected subscription argument as raw bytes, printed after `invalid subscription: `.
        subscription: BString,
    },
}

impl Message for ControlError {
    /// Appends the invalid-subscription diagnostic with the original bytes, without changing subscriptions.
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

contexts!(ControlError);

// ===== Events =====

/// Events' rules. Every rule is about a hook, so the kinds carry no aggregate prefix.
/// Invalid event names are owned diagnostic input, not references to registered hooks.
#[derive(Debug)]
pub enum EventsError {
    /// A monitor hook name must use the custom-event prefix.
    MonitorNamePrefix,
    /// An explicitly emitted event name must use the custom-event prefix.
    EventNamePrefix,
    /// A hook event name is neither custom nor a known built-in event.
    EventInvalid {
        /// Rejected event name as raw bytes, printed after `invalid event: `.
        name: BString,
    },
}

impl Message for EventsError {
    /// Appends the hook or event naming diagnostic without consulting or changing event registration.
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

contexts!(EventsError);

// ===== Format =====

/// The format language's rules, owning raw token remainders and field names independently of parser state.
#[derive(Debug)]
pub enum FormatError {
    /// A format replacement expression does not satisfy the language's syntax or value rules.
    ExpressionInvalid,
    /// A JSON document must contain input before its first NUL byte.
    JsonInputEmpty,
    /// The JSON document's root must be an object.
    JsonObjectExpected {
        /// Raw input remainder at the unexpected root token, previewed up to eight bytes.
        token: BString,
    },
    /// No tokens may follow the JSON document's root object.
    JsonTrailingData {
        /// Raw input remainder starting at the first trailing token, previewed up to eight bytes.
        token: BString,
    },
    /// JSON object nesting must not exceed the parser's depth limit.
    JsonDepthExceeded {
        /// Raw input remainder at the opening brace that exceeded the depth limit, previewed up to eight bytes.
        token: BString,
    },
    /// An object must not contain the same JSON key twice.
    JsonKeyDuplicate {
        /// Raw input remainder after the duplicated key, not the key itself, previewed up to eight bytes.
        token: BString,
    },
    /// A JSON object key must be followed by a colon.
    JsonColonMissing {
        /// Raw input remainder where the colon was expected, previewed up to eight bytes.
        token: BString,
    },
    /// A JSON object value must start with a string, scalar, object or array token.
    JsonObjectValueInvalid {
        /// Raw input remainder where an object member's value was expected, previewed up to eight bytes.
        token: BString,
    },
    /// JSON object members must be separated by commas with no trailing comma.
    JsonObjectInvalid {
        /// Raw input remainder at an invalid object separator or trailing comma, previewed up to eight bytes.
        token: BString,
    },
    /// A member of a tmux JSON array must be an object.
    JsonArrayMemberInvalid {
        /// Raw input remainder where an array member's opening brace was expected, previewed up to eight bytes.
        token: BString,
    },
    /// JSON array members must be separated by commas with no trailing comma.
    JsonArrayInvalid {
        /// Raw input remainder at an invalid array separator or trailing comma, previewed up to eight bytes.
        token: BString,
    },
    /// A JSON key must be a nonempty value enclosed in quotes.
    JsonKeyInvalid {
        /// Raw input remainder from the start of the malformed key, previewed up to eight bytes.
        token: BString,
    },
    /// A JSON string must be a nonempty value enclosed in quotes.
    JsonStringInvalid {
        /// Raw input remainder from the malformed string's opening quote, previewed up to eight bytes.
        token: BString,
    },
    /// A JSON number must be a signed integer in range with no redundant leading zero.
    JsonNumberInvalid {
        /// Raw input remainder from the rejected number token, previewed up to eight bytes.
        token: BString,
    },
    /// A JSON boolean must be spelled true or false.
    JsonBooleanInvalid {
        /// Raw input remainder from the rejected boolean token, previewed up to eight bytes.
        token: BString,
    },
    /// A JSON token must have a valid position, terminator and string escape sequence.
    JsonTokenInvalid {
        /// Raw input remainder from the byte where tokenization failed, previewed up to eight bytes.
        token: BString,
    },
    /// A required JSON field must exist on an object.
    JsonFieldMissing {
        /// Requested field name as raw bytes, quoted before `not found`.
        key: BString,
    },
    /// A required JSON string field must contain a string.
    JsonFieldString {
        /// Name of the field with a non-string value, quoted before `expected a string`.
        key: BString,
    },
    /// A required JSON number field must contain a number.
    JsonFieldNumber {
        /// Name of the field with a non-number value, quoted before `expected a number`.
        key: BString,
    },
    /// A required JSON boolean field must contain a boolean.
    JsonFieldBoolean {
        /// Name of the field with a non-boolean value, quoted before `expected a boolean`.
        key: BString,
    },
    /// A required JSON object field must contain an object.
    JsonFieldObject {
        /// Name of the field with a non-object value, quoted before `expected an object`.
        key: BString,
    },
    /// A required JSON array field must contain an array.
    JsonFieldArray {
        /// Name of the field with a non-array value, quoted before `expected an array`.
        key: BString,
    },
}

impl Message for FormatError {
    /// Appends the format or JSON diagnostic, putting field names first and limiting token views to eight bytes.
    /// The stored token stays intact; a longer remainder is indicated with an ellipsis.
    /// The table selects field, rule and token; preview truncation is separate from variant wording.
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
            write_message_parts(out, &[b"key \"", key, b"\" "]);
        }
        out.bytes(rule);
        if let Some(token) = token {
            write_json_token_preview(out, token);
        }
    }
}

/// Tokens retain the whole input remainder; only a nonempty diagnostic preview takes eight raw bytes.
fn write_json_token_preview(out: &mut ByteWriter, token: &[u8]) {
    if token.is_empty() {
        return;
    }
    out.bytes(b": ");
    out.bytes_precision(token, 8);
    if token.len() > 8 {
        out.bytes(b"...");
    }
}

contexts!(FormatError);

// ===== Process =====

/// Child processes' rules, owning command bytes and OS failures without retaining a process or pipe endpoint.
#[derive(Debug)]
pub enum ProcessError {
    /// The requested shell command could not be started as a job.
    JobNotStarted {
        /// Shell command that failed to launch as raw bytes, printed after `failed to run command: `.
        command: BString,
    },
    /// The job's parent-child socket pair could not be created.
    JobSocketPair {
        /// Job socket-pair creation error printed after `socketpair error: `.
        source: io::Error,
    },
    /// The job's child process could not be forked.
    JobFork {
        /// Job process fork error printed after `fork error: `.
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
        /// Pane-pipe socket-pair creation error printed after `socketpair error: `.
        source: io::Error,
    },
    /// The pane pipe's shell process could not be forked.
    PipePaneFork {
        /// Pane-pipe shell fork error printed after `fork error: `.
        source: io::Error,
    },
}

impl Message for ProcessError {
    /// Appends the job or pipe-pane diagnostic, preserving command bytes and the underlying OS failure wording.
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

contexts!(ProcessError);

#[cfg(test)]
mod tests {
    use super::{Message, build_bytes};

    /// Given every variant's frozen bytes, appending its message preserves the surrounding buffer as well.
    #[test]
    fn all_variant_messages_append_exact_bytes() {
        for (kind, expected) in mux::message_cases() {
            assert_appended_message(&kind, expected);
        }
        for (kind, expected) in config::message_cases() {
            assert_appended_message(&kind, expected);
        }
        for (kind, expected) in command::message_cases() {
            assert_appended_message(&kind, expected);
        }
        for (kind, expected) in server::message_cases() {
            assert_appended_message(&kind, expected);
        }
        for (kind, expected) in format::message_cases() {
            assert_appended_message(&kind, expected);
        }
    }

    /// Prefix and suffix sentinels catch replacement, truncation or extra bytes in the append-only renderer.
    fn assert_appended_message(kind: &dyn Message, expected: &[u8]) {
        assert_eq!(kind.message(), expected);
        let actual = build_bytes(|out| {
            out.bytes(b"\xffprefix\0");
            kind.write_message(out);
            out.bytes(b"\0suffix\xfe");
        });
        let mut surrounded = b"\xffprefix\0".to_vec();
        surrounded.extend_from_slice(expected);
        surrounded.extend_from_slice(b"\0suffix\xfe");
        assert_eq!(actual, surrounded);
    }

    mod mux {
        use super::super::{BString, Category, Error, Message, MuxError, NumberRefusal, WinLinkIndexFormat, io};

        /// Given every mux rule, when rendered, then its category is Mux and its message retains the tmux bytes.
        #[test]
        fn messages() {
            for (kind, expected) in message_cases() {
                let error = Error::from(kind);
                assert_eq!(error.category(), Category::Mux);
                assert_eq!(error.message(), expected, "{error:?}");
            }
        }

        /// Every mux variant, including both index wordings and floating swap directions.
        pub(super) fn message_cases() -> Vec<(MuxError, &'static [u8])> {
            vec![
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
            ]
        }
    }

    mod emulator {
        use super::super::{Category, EmulatorError, Error, Message};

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

    mod config {
        use super::super::{BString, Category, ConfigError, Error, Message, OptionName, io};

        /// Given every configuration rule, when rendered, then its category is Config and its tmux bytes stay exact.
        #[test]
        fn messages() {
            for (kind, text) in message_cases() {
                let error = Error::from(kind);
                assert_eq!(error.category(), Category::Config);
                assert_eq!(error.message(), text, "{error:?}");
            }
        }

        /// Every configuration variant, including supplied and omitted option names.
        pub(super) fn message_cases() -> Vec<(ConfigError, &'static [u8])> {
            vec![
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
            ]
        }
    }

    mod kernel {
        use super::super::{BString, Category, Error, KernelError, Message};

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

    mod command {
        use super::super::{
            BString, Category, CommandError, Error, Message, MuxError, NumberArgument, NumberRefusal,
            TargetObject,
        };

        /// Given every command rule, when rendered, then messages retain today's bytes and the Command category.
        #[test]
        fn messages() {
            for (kind, expected) in message_cases() {
                let error = Error::from(kind);
                assert_eq!(error.category(), Category::Command);
                assert_eq!(error.message(), expected, "{error:?}");
            }
        }

        /// Every command variant, including raw flags, ordered candidates and nested model causes.
        pub(super) fn message_cases() -> Vec<(CommandError, &'static [u8])> {
            vec![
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
            ]
        }
    }

    mod server {
        use super::super::{AclPrincipalKind, Category, Error, Message, PasteBufferLookup, ServerError, io};

        /// Given every server rule, when rendered, then its category is Server and its text matches tmux bytes.
        #[test]
        fn messages() {
            for (kind, text) in message_cases() {
                let error = Error::from(kind);
                assert_eq!(error.category(), Category::Server);
                assert_eq!(error.message(), text, "{error:?}");
            }
        }

        /// Every server variant, including user/group principals and all four paste-buffer lookups.
        pub(super) fn message_cases() -> Vec<(ServerError, &'static [u8])> {
            vec![
                (ServerError::SocketPathUnavailable, b"no suitable socket path"),
                (
                    ServerError::SocketDirectoryRelative {
                        path: b"dir-\xff".into(),
                    },
                    b"socket directory dir-\xff is not an absolute path",
                ),
                (
                    ServerError::SocketDirectoryParentTraversal {
                        path: b"/dir-\xff/..".into(),
                    },
                    b"socket directory /dir-\xff/.. contains ..",
                ),
                (
                    ServerError::SocketDirectoryResolve {
                        path: b"/dir-\xff".into(),
                        source: io::Error::from_raw_os_error(2),
                    },
                    b"couldn't resolve socket directory /dir-\xff (No such file or directory)",
                ),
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
            ]
        }
    }

    mod client {
        use super::super::{Category, ClientError, Error, Message, io};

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
                (ClientError::ConnectionMessageInvalid, b"invalid client message"),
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

    mod ui {
        use super::super::{BString, Category, Error, Message, UiError};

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

    mod tty {
        use super::super::{BString, Category, Error, Message, TtyError};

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

    mod control {
        use super::super::{BString, Category, ControlError, Error, Message};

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

    mod events {
        use super::super::{BString, Category, Error, EventsError, Message};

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

    mod format {
        use super::super::{BString, Category, Error, FormatError, Message};

        /// Given every expression and JSON rule, when rendered, then its bytes and Format category are preserved.
        #[test]
        fn messages() {
            for (kind, text) in message_cases() {
                let error = Error::from(kind);
                assert_eq!(error.category(), Category::Format);
                assert_eq!(error.message(), text, "{error:?}");
            }
        }

        /// Every format variant, including empty tokens and the eight-byte preview boundary.
        pub(super) fn message_cases() -> Vec<(FormatError, &'static [u8])> {
            vec![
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
            ]
        }
    }

    // Nesting must not reflow the original byte-pinned case list.
    #[rustfmt::skip]
    mod process {
        use super::super::{BString, Category, Error, Message, ProcessError, io};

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
                (ProcessError::PipePaneCompletionUnavailable, b"pipe-pane failed: command completion unavailable"),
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

    mod message {
        use std::io;

        use xerror::Context;

        use super::super::{Category, Code, Error, Message, ProcessError, Result};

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
}
