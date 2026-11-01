use bstr::BString;
use soma_text::c_string::c_string_bytes;

use super::notification_data::NotificationData;

macro_rules! define_notifications {
    ($($variant:ident => $name:expr,)+) => {
        /// A server event whose kind is known before it reaches subscribers.
        /// Owns the payload through synchronous dispatch; known variants fix the upstream event name.
        pub enum Notification {
            $(
                /// Carries owned event data under this variant's fixed upstream notification name.
                $variant(Box<NotificationData>),
            )+
            /// Carries an event whose name is supplied at runtime rather than fixed by the variant.
            Custom {
                /// NUL-bounded event-name bytes used for exact subscriber matching.
                name: BString,
                /// Values and target keys kept alive through synchronous dispatch.
                data: Box<NotificationData>,
            },
        }

        impl Notification {
            /// Takes ownership of a payload for an arbitrary NUL-bounded event name without dispatching it.
            pub fn custom(name: &[u8], data: Box<NotificationData>) -> Self {
                Self::Custom {
                    name: c_string_bytes(name).into(),
                    data,
                }
            }

            /// Borrows the fixed or custom name used for exact subscription matching.
            pub fn name(&self) -> &[u8] {
                match self {
                    $(Self::$variant(_) => $name,)+
                    Self::Custom { name, .. } => name,
                }
            }

            /// Borrows the owned payload without changing its target pins or items.
            pub fn data(&self) -> &NotificationData {
                match self {
                    $(Self::$variant(data) => data,)+
                    Self::Custom { data, .. } => data,
                }
            }

            /// Installs the public event key immediately before dispatch, as tmux does.
            pub fn prepare(&mut self) {
                match self {
                    $(Self::$variant(data) => data.set(b"event", $name),)+
                    Self::Custom { name, data } => data.set(b"event", name),
                }
            }
        }
    };
}

define_notifications! {
    AlertActivity => b"alert-activity",
    AlertBell => b"alert-bell",
    AlertSilence => b"alert-silence",
    ClientActive => b"client-active",
    ClientAttached => b"client-attached",
    ClientCreated => b"client-created",
    ClientClosed => b"client-closed",
    ClientDetached => b"client-detached",
    ClientFocusIn => b"client-focus-in",
    ClientFocusOut => b"client-focus-out",
    ClientResized => b"client-resized",
    ClientSessionChanged => b"client-session-changed",
    ClientLightTheme => b"client-light-theme",
    ClientDarkTheme => b"client-dark-theme",
    MarkedPaneChanged => b"marked-pane-changed",
    PaneActivity => b"pane-activity",
    PaneBell => b"pane-bell",
    PaneCommandFinished => b"pane-command-finished",
    PaneCommandStarted => b"pane-command-started",
    PaneCreated => b"pane-created",
    PaneDied => b"pane-died",
    PaneExited => b"pane-exited",
    PaneFocusIn => b"pane-focus-in",
    PaneFocusOut => b"pane-focus-out",
    PaneModeChanged => b"pane-mode-changed",
    PaneModeEntered => b"pane-mode-entered",
    PaneModeExited => b"pane-mode-exited",
    PaneMoved => b"pane-moved",
    PanePromptClosed => b"pane-prompt-closed",
    PanePromptOpened => b"pane-prompt-opened",
    PaneResized => b"pane-resized",
    PaneSetClipboard => b"pane-set-clipboard",
    PaneShellPrompt => b"pane-shell-prompt",
    PaneTitleChanged => b"pane-title-changed",
    SessionClosed => b"session-closed",
    SessionCreated => b"session-created",
    SessionAddedToGroup => b"session-added-to-group",
    SessionRenamed => b"session-renamed",
    SessionRemovedFromGroup => b"session-removed-from-group",
    SessionWindowChanged => b"session-window-changed",
    WindowCreated => b"window-created",
    WindowClosed => b"window-closed",
    WindowLayoutChanged => b"window-layout-changed",
    WindowLinked => b"window-linked",
    WindowPaneChanged => b"window-pane-changed",
    WindowRenamed => b"window-renamed",
    WindowResized => b"window-resized",
    WindowUnzoomed => b"window-unzoomed",
    WindowZoomed => b"window-zoomed",
    WindowUnlinked => b"window-unlinked",
    PasteBufferChanged => b"paste-buffer-changed",
    PasteBufferDeleted => b"paste-buffer-deleted",
}

#[cfg(test)]
mod tests {
    use bstr::{BString, ByteSlice};

    use super::{Notification, NotificationData};
    use crate::monitor::test_fixtures::visited;
    use crate::test_fixtures::EventsFixture;

    #[test]
    fn notification_kind_installs_the_event_item_without_losing_empty_values() {
        let fixture = EventsFixture::new();
        let mut data = NotificationData::new();
        data.set(b"pane", b"");

        let mut notification = Notification::PaneModeChanged(data);
        notification.prepare();
        let payload = notification.data();

        assert_eq!(notification.name(), b"pane-mode-changed");
        assert_eq!(payload.get(b"event"), Some(b"pane-mode-changed".as_bstr()));
        assert_eq!(payload.get(b"pane"), Some(b"".as_bstr()));
        assert_eq!(payload.get(b"missing"), None);
        assert_eq!(
            visited(fixture.borrow(), payload),
            [(BString::from(b"event"), b"pane-mode-changed".to_vec()), (BString::from(b"pane"), Vec::new()),]
        );
    }
}
