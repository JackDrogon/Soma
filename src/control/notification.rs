use crate::mux::{PaneId, SessionId, WindowId};
use crate::platform::bytes::ByteWriter;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum WindowScope {
    Linked,
    Unlinked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ControlNotification<'a> {
    PaneModeChanged(PaneId),
    LayoutChanged(&'a [u8]),
    WindowPaneChanged {
        window: WindowId,
        pane: PaneId,
    },
    WindowAdded {
        scope: WindowScope,
        window: WindowId,
    },
    WindowClosed {
        scope: WindowScope,
        window: WindowId,
    },
    WindowRenamed {
        scope: WindowScope,
        window: WindowId,
        name: &'a [u8],
    },
    SessionChanged {
        session: SessionId,
        name: &'a [u8],
    },
    ClientSessionChanged {
        client_name: &'a [u8],
        session: SessionId,
        session_name: &'a [u8],
    },
    ClientDetached(&'a [u8]),
    SessionRenamed {
        session: SessionId,
        name: &'a [u8],
    },
    SessionsChanged,
    SessionWindowChanged {
        session: SessionId,
        window: WindowId,
    },
    PasteBufferChanged(&'a [u8]),
    PasteBufferDeleted(&'a [u8]),
}

impl ControlNotification<'_> {
    pub(super) fn write_to(self, line: &mut ByteWriter) {
        match self {
            Self::PaneModeChanged(pane) => write!(line, "%pane-mode-changed {pane}"),
            Self::LayoutChanged(value) => {
                line.bytes(value);
            }
            Self::WindowPaneChanged {
                window,
                pane,
            } => write!(line, "%window-pane-changed {window} {pane}"),
            Self::WindowAdded {
                scope: WindowScope::Linked,
                window,
            } => write!(line, "%window-add {window}"),
            Self::WindowAdded {
                scope: WindowScope::Unlinked,
                window,
            } => write!(line, "%unlinked-window-add {window}"),
            Self::WindowClosed {
                scope: WindowScope::Linked,
                window,
            } => write!(line, "%window-close {window}"),
            Self::WindowClosed {
                scope: WindowScope::Unlinked,
                window,
            } => write!(line, "%unlinked-window-close {window}"),
            Self::WindowRenamed {
                scope,
                window,
                name,
            } => {
                match scope {
                    WindowScope::Linked => write!(line, "%window-renamed {window} "),
                    WindowScope::Unlinked => write!(line, "%unlinked-window-renamed {window} "),
                };
                line.bytes(name);
            }
            Self::SessionChanged {
                session,
                name,
            } => {
                write!(line, "%session-changed {session} ");
                line.bytes(name);
            }
            Self::ClientSessionChanged {
                client_name,
                session,
                session_name,
            } => {
                line.bytes(b"%client-session-changed ");
                line.bytes(client_name);
                write!(line, " {session} ");
                line.bytes(session_name);
            }
            Self::ClientDetached(name) => {
                line.bytes(b"%client-detached ");
                line.bytes(name);
            }
            Self::SessionRenamed {
                session,
                name,
            } => {
                write!(line, "%session-renamed {session} ");
                line.bytes(name);
            }
            Self::SessionsChanged => {
                line.bytes(b"%sessions-changed");
            }
            Self::SessionWindowChanged {
                session,
                window,
            } => write!(line, "%session-window-changed {session} {window}"),
            Self::PasteBufferChanged(name) => {
                line.bytes(b"%paste-buffer-changed ");
                line.bytes(name);
            }
            Self::PasteBufferDeleted(name) => {
                line.bytes(b"%paste-buffer-deleted ");
                line.bytes(name);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ControlNotification, PaneId, SessionId, WindowId, WindowScope};
    use crate::platform::bytes::build_bytes;

    fn line(notification: ControlNotification<'_>) -> Vec<u8> {
        build_bytes(|line| notification.write_to(line))
    }

    mod appending {
        use super::*;

        /// Given an existing line, when raw and formatted notifications append, then no bytes or framing are added.
        #[test]
        fn empty_names_and_raw_layout_bytes_preserve_the_existing_prefix() {
            // Given / When
            let bytes = build_bytes(|line| {
                line.bytes(b"prefix\xff");
                ControlNotification::LayoutChanged(b"layout\xfe").write_to(line);
                ControlNotification::SessionChanged {
                    session: SessionId::new(0),
                    name: b"",
                }
                .write_to(line);
                ControlNotification::PasteBufferDeleted(b"").write_to(line);
            });

            // Then
            assert_eq!(bytes, b"prefix\xfflayout\xfe%session-changed $0 %paste-buffer-deleted ");
        }
    }

    #[test]
    fn notification_lines_match_the_control_protocol_byte_for_byte() {
        let pane = PaneId::new(7);
        let window = WindowId::new(8);
        let session = SessionId::new(9);
        let cases = [
            (ControlNotification::PaneModeChanged(pane), b"%pane-mode-changed %7".as_slice()),
            (
                ControlNotification::LayoutChanged(b"%layout-change @8 tiled tiled *"),
                b"%layout-change @8 tiled tiled *".as_slice(),
            ),
            (
                ControlNotification::WindowPaneChanged {
                    window,
                    pane,
                },
                b"%window-pane-changed @8 %7".as_slice(),
            ),
            (
                ControlNotification::WindowAdded {
                    scope: WindowScope::Linked,
                    window,
                },
                b"%window-add @8".as_slice(),
            ),
            (
                ControlNotification::WindowAdded {
                    scope: WindowScope::Unlinked,
                    window,
                },
                b"%unlinked-window-add @8".as_slice(),
            ),
            (
                ControlNotification::WindowClosed {
                    scope: WindowScope::Linked,
                    window,
                },
                b"%window-close @8".as_slice(),
            ),
            (
                ControlNotification::WindowClosed {
                    scope: WindowScope::Unlinked,
                    window,
                },
                b"%unlinked-window-close @8".as_slice(),
            ),
            (
                ControlNotification::WindowRenamed {
                    scope: WindowScope::Linked,
                    window,
                    name: b"name-\xff",
                },
                b"%window-renamed @8 name-\xff".as_slice(),
            ),
            (
                ControlNotification::WindowRenamed {
                    scope: WindowScope::Unlinked,
                    window,
                    name: b"name-\xff",
                },
                b"%unlinked-window-renamed @8 name-\xff".as_slice(),
            ),
            (
                ControlNotification::SessionChanged {
                    session,
                    name: b"session-\xfe",
                },
                b"%session-changed $9 session-\xfe".as_slice(),
            ),
            (
                ControlNotification::ClientSessionChanged {
                    client_name: b"/dev/pts/1",
                    session,
                    session_name: b"session-\xfe",
                },
                b"%client-session-changed /dev/pts/1 $9 session-\xfe".as_slice(),
            ),
            (ControlNotification::ClientDetached(b"/dev/pts/1"), b"%client-detached /dev/pts/1".as_slice()),
            (
                ControlNotification::SessionRenamed {
                    session,
                    name: b"session-\xfe",
                },
                b"%session-renamed $9 session-\xfe".as_slice(),
            ),
            (ControlNotification::SessionsChanged, b"%sessions-changed".as_slice()),
            (
                ControlNotification::SessionWindowChanged {
                    session,
                    window,
                },
                b"%session-window-changed $9 @8".as_slice(),
            ),
            (
                ControlNotification::PasteBufferChanged(b"buffer-\xfd"),
                b"%paste-buffer-changed buffer-\xfd".as_slice(),
            ),
            (
                ControlNotification::PasteBufferDeleted(b"buffer-\xfd"),
                b"%paste-buffer-deleted buffer-\xfd".as_slice(),
            ),
        ];

        for (notification, expected) in cases {
            assert_eq!(line(notification), expected);
        }
    }
}
