use super::mode::copy::{window_copy_drag_release, window_copy_drag_update};
use crate::client::ClientView;
use crate::command::CommandBorrow;
use crate::command::pane::join::cmd_join_pane_mouse_move;
use crate::command::pane::resize::{
    cmd_resize_pane_mouse_resize_move_floating, cmd_resize_pane_mouse_resize_tiled,
};
use crate::command::pane::split::cmd_split_window_mouse_resize;
use crate::kernel::model_key::ClientKey;
use crate::kernel::mouse::MouseEvent;
use crate::tty::DragAction;

/// Which installed terminal action to read without consuming its slot or ending the live drag.
pub(crate) enum DragCallback {
    Update,
    Release,
}

/// Snapshots the installed action, releasing the client/TTY borrow before executing it.
/// Release dispatch leaves the live drag intact for the caller's subsequent `end_drag`.
pub(crate) fn dispatch_installed(
    command: CommandBorrow<'_>,
    client: ClientKey,
    mouse: &MouseEvent,
    kind: DragCallback,
) {
    let action = ClientView::new(command.clients(), client).read(|client| match kind {
        DragCallback::Update => Some(
            client
                .tty()
                .drag_update()
                .expect("drag update action missing"),
        ),
        DragCallback::Release => client
            .tty()
            .drag_release(),
    });
    if let Some(action) = action {
        dispatch(command, action, client, mouse);
    }
}

/// Executes a command/mode drag action without retaining client or model borrows.
pub(crate) fn dispatch(command: CommandBorrow<'_>, action: DragAction, client: ClientKey, mouse: &MouseEvent) {
    match action {
        DragAction::JoinMove => cmd_join_pane_mouse_move(command, client, mouse),
        DragAction::ResizeFloating => cmd_resize_pane_mouse_resize_move_floating(command, client, mouse),
        DragAction::ResizeTiled => cmd_resize_pane_mouse_resize_tiled(command, client, mouse),
        DragAction::SplitResize => cmd_split_window_mouse_resize(command, client, mouse),
        DragAction::CopyUpdate => window_copy_drag_update(command, client, mouse),
        DragAction::CopyRelease => window_copy_drag_release(command, client, mouse),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::test_support::root::clients::register_test_client;
    use crate::kernel::geometry::Point;

    #[test]
    fn updates_dispatch_after_the_lookup_and_preserve_the_release_slot() {
        let core = crate::command::test_support::test_core();
        let key = register_test_client(&core, b"drag");
        let view = ClientView::new(core.client_borrow(), key);
        for action in [DragAction::JoinMove, DragAction::ResizeFloating, DragAction::ResizeTiled] {
            view.update(|client| {
                let tty = client.tty_mut();
                tty.note_drag(0, Point::default());
                tty.set_drag_update(Some(action));
                tty.set_drag_release(Some(DragAction::CopyRelease));
            });

            // A missing target makes the original handler re-enter the client registry to clear update.
            dispatch_installed(core.command_borrow(), key, &MouseEvent::default(), DragCallback::Update);

            view.read(|client| {
                let tty = client.tty();
                assert_eq!(tty.drag_update(), None);
                assert_eq!(tty.drag_release(), Some(DragAction::CopyRelease));
                assert!(tty.is_dragging());
            });
        }
    }

    #[test]
    fn release_dispatch_does_not_end_the_live_drag_or_consume_its_slot() {
        let core = crate::command::test_support::test_core();
        let key = register_test_client(&core, b"release");
        let view = ClientView::new(core.client_borrow(), key);
        view.update(|client| {
            let tty = client.tty_mut();
            tty.note_drag(0, Point::default());
            tty.set_last_mouse_pane(42);
            tty.grab_slider(7);
            tty.set_drag_update(Some(DragAction::CopyUpdate));
            tty.set_drag_release(Some(DragAction::SplitResize));
        });

        // SplitResize reads the live pane ID before clearing update for this missing pane.
        dispatch_installed(core.command_borrow(), key, &MouseEvent::default(), DragCallback::Release);

        view.read(|client| {
            let tty = client.tty();
            assert_eq!(tty.drag_update(), None);
            assert_eq!(tty.drag_release(), Some(DragAction::SplitResize));
            assert_eq!(tty.last_mouse_pane(), Some(42));
            assert!(tty.is_dragging());
            assert!(tty.is_slider_scrolling());
            assert_eq!(tty.slider_grab(), 7);
        });
        view.update(|client| {
            client
                .tty_mut()
                .set_drag_release(None)
        });
        dispatch_installed(core.command_borrow(), key, &MouseEvent::default(), DragCallback::Release);
        assert!(view.read(|client| {
            client
                .tty()
                .is_dragging()
        }));
    }
}
