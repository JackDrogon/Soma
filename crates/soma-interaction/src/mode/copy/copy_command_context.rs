use std::cell::RefCell;
use std::rc::Rc;

use bstr::{BStr, BString, ByteSlice};
use soma_command::command_borrow::CommandBorrow;
use soma_format::format_tree::{FormatFlags, FormatTree};
use soma_format::jobs::cache_identity::FormatTag;
use soma_kernel::model_key::{ClientKey, SessionKey, WinLinkKey};
use soma_kernel::mouse::MouseEvent;
use soma_language::args::Args;
use soma_text::c_string::c_string_bytes;
use soma_ui::mode::copy::copy_mode_state::CopyModeState;
use soma_ui::mode::descriptor::ModeCommandArgs;
use soma_ui::mode::mode_ctx::ModeCtx;

/// One parsed copy command's borrowed binding and handler arguments.
/// Mirrors `struct window_copy_cmd_state`; registry keys identify targets without owning them.
/// The shared mode allocation survives callbacks, but its borrows must end before reentrant output.
pub(super) struct CopyCommandContext<'a> {
    command: CommandBorrow<'a>,
    args: &'a Args,
    wargs: &'a Args,
    mouse: Option<&'a mut MouseEvent>,
    client: Option<ClientKey>,
    session: Option<SessionKey>,
    winlink: Option<WinLinkKey>,
    state: Rc<RefCell<CopyModeState>>,
}

/// Owned output options expanded before selection extraction or reentrant pane output.
/// The optional session key identifies pipe context without pinning it; scheduling owns the eventual pin.
#[derive(Debug)]
pub(super) struct CopyOutput {
    prefix: Option<BString>,
    command: Option<BString>,
    session: Option<SessionKey>,
    set_paste: bool,
    set_clipboard: bool,
}

impl CopyOutput {
    /// Store expanded prefix/command bytes, session identity and independent paste/clipboard destinations.
    /// This only captures intent; it neither starts a job nor writes bytes.
    fn new(
        prefix: Option<BString>,
        command: Option<BString>,
        session: Option<SessionKey>,
        set_paste: bool,
        set_clipboard: bool,
    ) -> Self {
        Self {
            prefix,
            command,
            session,
            set_paste,
            set_clipboard,
        }
    }

    /// Borrow the expanded paste-buffer naming prefix, or `None` to use normal automatic naming.
    pub(super) fn prefix(&self) -> Option<&BStr> {
        self.prefix
            .as_deref()
            .map(|value| value.as_bstr())
    }

    /// Borrow the expanded pipe command; `None` leaves command choice to the global default.
    pub(super) fn command(&self) -> Option<&BStr> {
        self.command
            .as_deref()
            .map(|value| value.as_bstr())
    }

    /// Session identity for deferred pipe execution; `None` means no session-backed output context.
    pub(super) fn session(&self) -> Option<SessionKey> {
        self.session
    }

    /// Report output requests as `(paste_storage, clipboard_output)`; global clipboard policy is checked later.
    pub(super) fn destinations(&self) -> (bool, bool) {
        (self.set_paste, self.set_clipboard)
    }
}

impl<'a> CopyCommandContext<'a> {
    /// Retains the binding inputs and parsed arguments for one copy command dispatch.
    pub(crate) fn new(
        command: CommandBorrow<'a>,
        arguments: ModeCommandArgs<'a>,
        wargs: &'a Args,
        state: Rc<RefCell<CopyModeState>>,
    ) -> Self {
        Self {
            command,
            args: arguments.arguments,
            wargs,
            mouse: arguments.mouse,
            client: arguments.client,
            session: arguments.session,
            winlink: arguments.winlink,
            state,
        }
    }

    /// Copies the command inputs without retaining the role root.
    pub(crate) fn command(&self) -> CommandBorrow<'a> {
        self.command
    }

    /// Returns the parsed handler arguments for their original borrow lifetime.
    pub(crate) fn wargs(&self) -> &'a Args {
        self.wargs
    }

    /// Borrows the optional mouse event without extending its exclusive borrow.
    pub(crate) fn mouse(&self) -> Option<&&'a mut MouseEvent> {
        self.mouse
            .as_ref()
    }

    /// Mutably borrows the optional mouse event for selection updates.
    pub(crate) fn mouse_mut(&mut self) -> &mut Option<&'a mut MouseEvent> {
        &mut self.mouse
    }

    /// Copies the client that issued this copy command, if any.
    pub(crate) fn client(&self) -> Option<ClientKey> {
        self.client
    }

    /// Copies the session selected for this copy command, if any.
    pub(crate) fn session(&self) -> Option<SessionKey> {
        self.session
    }

    /// Borrows the shared mode allocation without holding a mode-state guard.
    pub(crate) fn state(&self) -> &Rc<RefCell<CopyModeState>> {
        &self.state
    }

    /// Inspect the issuing client's TTY drag state; a missing client is not dragging.
    pub(super) fn is_dragging(&self, _context: &ModeCtx<'_>) -> bool {
        self.command
            .clients()
            .with_clients(|clients| {
                self.client
                    .and_then(|key| clients.client(key))
                    .is_some_and(|client| {
                        client
                            .tty()
                            .is_dragging()
                    })
            })
    }

    /// Snapshot format-expanded buffer prefix and optional pipe command before output begins.
    /// `-P` disables paste storage and `-C` disables clipboard output; pipe commands need a session.
    /// Format expansion may reenter the mode, so this holds no mode-state borrow.
    pub(super) fn expanded_output(&self, context: &ModeCtx<'_>, pipe: bool) -> CopyOutput {
        let arguments = self.wargs;
        let session = self.session;
        let set_paste = arguments.flag_count(b'P') == 0;
        let set_clipboard = arguments.flag_count(b'C') == 0;
        let expand = |format: &BStr| self.expand_format(context, format);
        let prefix_argument = if pipe && arguments.count() == 2 {
            arguments.string(1)
        } else if !pipe && arguments.count() == 1 {
            arguments.string(0)
        } else {
            None
        };
        let prefix = prefix_argument.map(expand);
        let command = if pipe && session.is_some() {
            match arguments.string(0) {
                Some(value) if !value.is_empty() => Some(expand(value)),
                _ => None,
            }
        } else {
            None
        };
        CopyOutput::new(prefix, command, session, set_paste, set_clipboard)
    }

    /// Expand raw format bytes against this command's client/session/window and the current pane.
    /// Returns owned bytes so format callbacks run without retaining a copy-state borrow.
    pub(super) fn expand_format(&self, context: &ModeCtx<'_>, format: &BStr) -> BString {
        let mut tree = FormatTree::new(
            context
                .input()
                .formats(),
            None,
            None,
            FormatTag::None,
            FormatFlags::empty(),
        );
        tree.defaults_by_key(self.client, self.session, self.winlink, Some(context.pane_key()));
        tree.expand(format)
    }

    /// Replace remembered search bytes from argument zero, expanding formats for the binding's `-F`.
    /// Missing or empty input/expansion returns `false` without replacement; stored bytes stop at NUL.
    /// Expansion precedes the state borrow because formats may reenter. Port of `window_copy_expand_search_string()`.
    pub(super) fn expand_search_string(&self, context: &ModeCtx<'_>) -> bool {
        let arguments = self.wargs;
        let Some(search) = arguments.string(0) else {
            return false;
        };
        if search.is_empty() {
            return false;
        }
        let original_arguments = self.args;
        let search = if original_arguments.flag_count(b'F') != 0 {
            let mut tree = FormatTree::new(
                context
                    .input()
                    .formats(),
                None,
                None,
                FormatTag::None,
                FormatFlags::empty(),
            );
            tree.defaults_by_key(None, None, None, Some(context.pane_key()));
            let expanded = tree.expand(search);
            if expanded.is_empty() {
                return false;
            }
            BString::from(c_string_bytes(&expanded))
        } else {
            BString::from(c_string_bytes(search))
        };
        self.state
            .borrow_mut()
            .search_mut()
            .replace_text(Some(search));
        true
    }
}

#[cfg(test)]
mod tests {
    use soma_language::arg_value::ArgValue;
    use soma_language::args::Args;
    use soma_language::argument_parse_spec::{ArgumentParseKind, ArgumentParseSpec};

    use super::*;

    #[test]
    fn borrowed_arguments_preserve_blocks_and_raw_strings_until_the_parse_scope_ends() {
        use soma_command::parser;

        use crate::test_fixtures::root;
        let (core, state) = root::copy_state(8, 4);
        let state = Rc::new(RefCell::new(state));
        let mut binding = Args::default();
        binding.set(b'F', None, false);
        binding.set(b'N', Some(ArgValue::from("7")), false);
        let block = parser::entry::parse(core.command_borrow(), b"send-keys '%1'", None).unwrap();
        let spec = ArgumentParseSpec {
            template: "",
            lower: 2,
            upper: 2,
            cb: Some(|_, _, _| Ok(ArgumentParseKind::ARGS_PARSE_COMMANDS_OR_STRING)),
        };
        for _ in 0..2 {
            let mut values = [
                ArgValue::from("copy-command"),
                ArgValue::from(Rc::clone(&block)),
                ArgValue::from(b"raw-\xff-%1-#{copy_cursor_x}"),
            ];
            let parsed = spec
                .parse(&mut values, b"copy-command", b"")
                .unwrap();
            {
                let command = CopyCommandContext {
                    command: core.command_borrow(),
                    args: &binding,
                    wargs: &parsed,
                    mouse: None,
                    client: None,
                    session: None,
                    winlink: None,
                    state: Rc::clone(&state),
                };
                assert_eq!(
                    command
                        .args
                        .flag_count(b'F'),
                    1
                );
                assert_eq!(
                    command
                        .args
                        .get(b'N'),
                    Some(BStr::new(b"7"))
                );
                assert_eq!(
                    command
                        .args
                        .number(b'N', 1, 9)
                        .unwrap(),
                    7
                );
                assert_eq!(
                    command
                        .wargs
                        .count(),
                    2
                );
                assert_eq!(
                    command
                        .wargs
                        .string(0),
                    Some(BStr::new(b"send-keys \"%1\""))
                );
                assert_eq!(
                    command
                        .wargs
                        .string(1),
                    Some(BStr::new(b"raw-\xff-%1-#{copy_cursor_x}"))
                );
                let borrowed = command
                    .wargs
                    .string(0)
                    .unwrap();
                let stored = parsed
                    .string(0)
                    .unwrap();
                assert_eq!(borrowed.as_ptr(), stored.as_ptr());
                assert_eq!(Rc::strong_count(&block), 2);
            }
            // The context neither clones nor drops the parsed owner; the iteration still owns it.
            assert_eq!(Rc::strong_count(&block), 2);
        }
        assert_eq!(Rc::strong_count(&block), 1);
        let weak = Rc::downgrade(&block);
        drop(block);
        assert!(
            weak.upgrade()
                .is_none()
        );
    }
}
