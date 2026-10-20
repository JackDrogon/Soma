use super::list::{TreeInput, run_command, zoom_tree};
use crate::command::CommandBorrow;
use crate::format::pane_presentation_access::WINDOW_CLIENT_DEFAULT_FORMAT;
use crate::kernel::key::Key;
use crate::process::MessageType;
use crate::server::ServerActions;
use crate::server::pane_mode::reset_pane;
use crate::ui::mode::ModeCtx;
use crate::ui::mode::client::ClientModeItem;
use crate::ui::mode::client::client_mode_state::{
    ClientModeState, WINDOW_CLIENT_DEFAULT_COMMAND, WINDOW_CLIENT_DEFAULT_KEY_FORMAT, WINDOW_CLIENT_MENU_ITEMS,
};
use crate::ui::mode::descriptor::{ModeInitArgs, ModeKeyArgs};
use crate::ui::mode::list::ModeTree;
use bstr::BString;
use std::rc::Rc;

/// Installs choose-client state, selects the info/preview view, applies zoom and builds/draws rows.
/// Port of `window_client_init()`; returns true after installing the mode state.
pub(crate) fn window_client_init(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    init: ModeInitArgs<'_>,
) -> bool {
    // Step 1: interpret the command arguments into the initial state.
    let arguments = init
        .arguments
        .as_deref();
    let tree = ModeTree::for_mode::<ClientModeState>(context, arguments, &WINDOW_CLIENT_MENU_ITEMS);
    let mut state = ClientModeState::new(
        tree.clone(),
        Vec::new(),
        BString::default(),
        BString::default(),
        BString::default(),
        false,
        false,
    );
    state.set_hide_preview_this_pane(arguments.is_some_and(|arguments| arguments.flag_count(b'h') != 0));
    state.set_preview_is_info(arguments.is_some_and(|arguments| arguments.flag_count(b'i') != 0));
    state.set_format(match arguments {
        Some(arguments) if arguments.flag_count(b'F') != 0 => BString::new(
            arguments
                .get(b'F')
                .expect("-F has a value")
                .to_vec(),
        ),
        _ => BString::from(WINDOW_CLIENT_DEFAULT_FORMAT.to_bytes()),
    });
    state.set_key_format(match arguments {
        Some(arguments) if arguments.flag_count(b'K') != 0 => BString::new(
            arguments
                .get(b'K')
                .expect("-K has a value")
                .to_vec(),
        ),
        _ => BString::from(WINDOW_CLIENT_DEFAULT_KEY_FORMAT.to_bytes()),
    });
    state.set_command(match arguments {
        Some(arguments) if arguments.count() != 0 => BString::new(
            arguments
                .string(0)
                .expect("first argument exists")
                .to_vec(),
        ),
        _ => BString::from(WINDOW_CLIENT_DEFAULT_COMMAND.to_bytes()),
    });
    // Step 2: install before zoom and the first build, whose callbacks reenter the state.
    let preview_is_info = state.preview_is_info();
    context.install_state(state, false);
    zoom_tree(command, &tree, arguments);
    if preview_is_info {
        tree.set_view_name(b"info");
    } else {
        tree.set_view_name(b"preview");
    }
    tree.rebuild(command.ui());
    tree.draw(command.ui());
    true
}

/// Applies shared tree input before detach/suspend, info toggling and chosen-client command submission.
pub(crate) fn window_client_mode_key(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    arguments: ModeKeyArgs<'_>,
) {
    // Step 1: retain formats and the facade, not a mode-state borrow, across tree callbacks.
    let mut key = arguments.key;
    let state = context.state::<ClientModeState>();
    let (tree, command_template) = {
        let state = state.borrow();
        (
            state
                .tree()
                .clone(),
            state
                .command()
                .clone(),
        )
    };
    // Step 2: shared navigation rewrites shortcuts before client actions consume them.
    let mut finished =
        TreeInput::new(&tree).handle_key(command, arguments.client, &mut key, arguments.mouse, None, None);
    match u64::from(key) {
        100 | 120 | 122 => {
            let item = tree
                .current_item()
                .client();
            window_client_detach(command, &tree, &item, key);
            tree.rebuild(command.ui());
        }
        68 | 88 | 90 => {
            tree.each_tagged(|item| window_client_detach(command, &tree, &item.client(), key), false);
            tree.rebuild(command.ui());
        }
        105 => {
            let preview_is_info = {
                let mut state = state.borrow_mut();
                let preview_is_info = !state.preview_is_info();
                state.set_preview_is_info(preview_is_info);
                preview_is_info
            };
            if preview_is_info {
                tree.set_view_name(b"info");
            } else {
                tree.set_view_name(b"preview");
            }
            tree.rebuild(command.ui());
        }
        13 => {
            let item = tree
                .current_item()
                .client();
            let name = command
                .clients()
                .with_clients(|clients| {
                    let client = clients
                        .client(item.client_key())
                        .expect("pinned client");
                    BString::from(client.tty_name())
                });
            run_command(command, arguments.client, None, &command_template, &name);
            finished = true;
        }
        _ => {}
    }
    // Step 3: query attachment after the action before deciding whether to close or redraw.
    if finished || ServerActions::new(command.server()).attached_client_count() == 0 {
        reset_pane(command.server(), context.pane_key());
    } else {
        tree.draw(command.ui());
        tree.mark_redraw(command.ui());
    }
}

/// Moves selection before detaching or suspending the client retained by the mode state.
fn window_client_detach(command: CommandBorrow<'_>, tree: &ModeTree, item: &Rc<ClientModeItem>, key: Key) {
    if Rc::ptr_eq(
        item,
        &tree
            .current_item()
            .client(),
    ) {
        tree.down(false);
    }
    let actions = ServerActions::new(command.server());
    if key == Key::from_char('d') || key == Key::from_char('D') {
        actions.detach_client(item.client_key(), MessageType::MSG_DETACH);
    } else if key == Key::from_char('x') || key == Key::from_char('X') {
        actions.detach_client(item.client_key(), MessageType::MSG_DETACHKILL);
    } else if key == Key::from_char('z') || key == Key::from_char('Z') {
        actions.suspend_client(item.client_key());
    }
}
