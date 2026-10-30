use crate::client::Client;
use crate::config::options::OptionOwner;
use crate::format::FormatTree;
use crate::format::pane_presentation_access::WINDOW_CLIENT_DEFAULT_FORMAT;
use crate::format::value::{bool_value, literal_value, number_value};
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::theme::ClientTheme;
use crate::mux::ModelRegistry;
use crate::platform::account::user_name;
use bstr::BString;

/// Reads a target client's flag as decimal `0` or `1`; returns `None` without that client.
fn client_flag(tree: &FormatTree, flag: ClientFlags) -> Option<BString> {
    number_value(tree.with_target_client(|client| {
        client
            .flags()
            .intersects(flag)
    })? as u8)
}

/// Port of `format_cb_window_bigger()`; produces `#{window_bigger}` as `1` if the client view is clipped, else `0`.
/// Returns `None` without a target client.
pub(super) fn format_cb_window_bigger(tree: &mut FormatTree) -> Option<BString> {
    let (bigger, _) = tree.with_target_client(|client| {
        client
            .tty()
            .window_view()
    })?;
    Some(bool_value(bigger))
}
/// Port of `format_cb_window_offset_x()`; produces `#{window_offset_x}` as the client's window-view X offset.
/// Returns `None` without a target client or when the window fits its view.
pub(super) fn format_cb_window_offset_x(tree: &mut FormatTree) -> Option<BString> {
    let (bigger, view) = tree.with_target_client(|client| {
        client
            .tty()
            .window_view()
    })?;
    if !bigger {
        return None;
    }
    number_value(
        view.origin
            .x,
    )
}
/// Port of `format_cb_window_offset_y()`; produces `#{window_offset_y}` as the client's window-view Y offset.
/// Returns `None` without a target client or when the window fits its view.
pub(super) fn format_cb_window_offset_y(tree: &mut FormatTree) -> Option<BString> {
    let (bigger, view) = tree.with_target_client(|client| {
        client
            .tty()
            .window_view()
    })?;
    if !bigger {
        return None;
    }
    number_value(
        view.origin
            .y,
    )
}

/// Port of `format_cb_client_cell_height()`; produces `#{client_cell_height}` as cell height in pixels.
/// Returns `None` without a target client or before its TTY starts.
pub(super) fn format_cb_client_cell_height(tree: &mut FormatTree) -> Option<BString> {
    tree.with_target_client(|client| {
        let pixels = client.terminal_cell_pixels()?;
        number_value(pixels.height)
    })?
}
/// Port of `format_cb_client_cell_width()`; produces `#{client_cell_width}` as cell width in pixels.
/// Returns `None` without a target client or before its TTY starts.
pub(super) fn format_cb_client_cell_width(tree: &mut FormatTree) -> Option<BString> {
    tree.with_target_client(|client| {
        let pixels = client.terminal_cell_pixels()?;
        number_value(pixels.width)
    })?
}
/// Port of `format_cb_client_colours()`; produces `#{client_colours}` as 16777216, 256, 16, 8 or 2 colours.
/// RGB takes precedence over 256-colour support; returns `None` without a client or before its TTY starts.
pub(super) fn format_cb_client_colours(tree: &mut FormatTree) -> Option<BString> {
    number_value(tree.with_target_client(Client::terminal_colours)??)
}
/// Port of `format_cb_client_control_mode()`; produces `#{client_control_mode}` as `1` for control mode, else `0`.
/// Returns `None` without a target client.
pub(super) fn format_cb_client_control_mode(tree: &mut FormatTree) -> Option<BString> {
    client_flag(tree, ClientFlags::CONTROL)
}

/// Port of `format_cb_client_discarded()`; produces `#{client_discarded}` as bytes discarded for a lagging client.
/// Returns `None` without a target client.
pub(super) fn format_cb_client_discarded(tree: &mut FormatTree) -> Option<BString> {
    tree.with_target_client(|client| number_value(client.discarded()))?
}

/// Port of `format_cb_client_flags()`; produces `#{client_flags}` as the client's printable flag list.
/// Returns `None` without a target client.
pub(super) fn format_cb_client_flags(ft: &mut FormatTree) -> Option<BString> {
    ft.with_target_client(|client| literal_value(&client.flags_text()))
}
/// Port of `format_cb_client_height()`; produces `#{client_height}` as terminal height in rows.
/// Returns `None` without a target client or before its TTY starts.
pub(super) fn format_cb_client_height(tree: &mut FormatTree) -> Option<BString> {
    number_value(tree.with_target_client(Client::terminal_height)??)
}
/// Port of `format_cb_client_key_table()`; produces `#{client_key_table}` as the current key table's name.
/// Active clients must have a key table; returns `None` without a target client.
pub(super) fn format_cb_client_key_table(tree: &mut FormatTree) -> Option<BString> {
    tree.with_target_client(|client| {
        let key_table = client
            .key_table()
            .expect("active client has a key table");
        Some(literal_value(
            key_table
                .table()
                .name(),
        ))
    })?
}

/// Port of `format_cb_client_last_session()`; produces `#{client_last_session}` as the previous session's name.
/// Returns `None` without a target client or a still-live last session.
pub(super) fn format_cb_client_last_session(tree: &mut FormatTree) -> Option<BString> {
    let key = tree.with_target_client(Client::last_session_key)??;
    tree.borrow()
        .with_registry(|registry| {
            let session = registry.session(key)?;
            if !registry
                .session_records()
                .is_alive(key)
            {
                return None;
            }
            Some(literal_value(session.name()))
        })
}
/// Port of `format_cb_client_name()`; produces `#{client_name}` as the client's raw name bytes.
/// Returns `None` without a target client.
pub(super) fn format_cb_client_name(tree: &mut FormatTree) -> Option<BString> {
    tree.with_target_client(|client| Some(literal_value(client.name())))?
}

/// Port of `format_cb_client_pid()`; produces `#{client_pid}` as the client process's decimal PID.
/// Returns `None` without a target client.
pub(super) fn format_cb_client_pid(tree: &mut FormatTree) -> Option<BString> {
    tree.with_target_client(|client| {
        number_value(i64::from(
            client
                .pid()
                .as_raw(),
        ))
    })?
}

/// Port of `format_cb_client_prefix()`; produces `#{client_prefix}` as `1` outside the default key table, else `0`.
/// Resolves the session's `key-table` option, falling back to `root`; returns `None` without a target client.
pub(super) fn format_cb_client_prefix(tree: &mut FormatTree) -> Option<BString> {
    let (session, table) = tree.with_target_client(|client| {
        let key_table = client
            .key_table()
            .expect("active client has a key table");
        (
            client.session_key(),
            BString::from(
                key_table
                    .table()
                    .name(),
            ),
        )
    })?;
    let name = match session {
        Some(session) => tree
            .borrow()
            .options(OptionOwner::Session(session))
            .string(b"key-table"),
        None => BString::default(),
    };
    let name = if name.is_empty() {
        b"root".as_slice()
    } else {
        name.as_slice()
    };
    Some(bool_value(table.as_slice() != name))
}
/// Port of `format_cb_client_readonly()`; produces `#{client_readonly}` as `1` for a read-only client, else `0`.
/// Returns `None` without a target client.
pub(super) fn format_cb_client_readonly(tree: &mut FormatTree) -> Option<BString> {
    client_flag(tree, ClientFlags::READ_ONLY)
}

/// Port of `format_cb_client_session()`; produces `#{client_session}` as the attached session's name.
/// Returns `None` without a target client or an attached session.
pub(super) fn format_cb_client_session(tree: &mut FormatTree) -> Option<BString> {
    let key = tree.with_target_client(Client::session_key)?;
    tree.with_model(key, ModelRegistry::session, |session| literal_value(session.name()))
}
/// Port of `format_cb_client_termfeatures()`; produces `#{client_termfeatures}` as the terminal feature list.
/// Returns `None` without a target client; no features produces an empty value.
pub(super) fn format_cb_client_termfeatures(tree: &mut FormatTree) -> Option<BString> {
    tree.with_target_client(Client::terminal_features_text)
}

/// Port of `format_cb_client_termname()`; produces `#{client_termname}` as the reported terminal name.
/// Returns `None` without a target client or before its terminal name is identified.
pub(super) fn format_cb_client_termname(tree: &mut FormatTree) -> Option<BString> {
    tree.with_target_client(|client| {
        Some(literal_value(
            client
                .term_name()?
                .as_ref(),
        ))
    })?
}

/// Port of `format_cb_client_termtype()`; produces `#{client_termtype}` as the reported terminal type.
/// Returns `None` without a target client, or an empty value when its type is unavailable.
pub(super) fn format_cb_client_termtype(tree: &mut FormatTree) -> Option<BString> {
    tree.with_target_client(|client| {
        let term_type = client
            .term_type()
            .map_or(b"".as_slice(), AsRef::as_ref);
        Some(literal_value(term_type))
    })?
}

/// Port of `format_cb_client_tty()`; produces `#{client_tty}` as the client's terminal device name.
/// Returns `None` without a target client.
pub(super) fn format_cb_client_tty(tree: &mut FormatTree) -> Option<BString> {
    tree.with_target_client(|client| Some(literal_value(client.tty_name())))?
}

/// Port of `format_cb_client_uid()`; produces `#{client_uid}` as the peer's decimal UID.
/// Returns `None` without a target client or when the peer UID is unknown.
pub(super) fn format_cb_client_uid(tree: &mut FormatTree) -> Option<BString> {
    let uid = tree.with_target_client(Client::peer_uid)?;
    if uid != u32::MAX {
        return number_value(i64::from(uid));
    }
    None
}
/// Port of `format_cb_client_user()`; produces `#{client_user}` from the cache or a synchronous account lookup.
/// Caches a successful name on the client; returns `None` without a client, known UID or account name.
pub(super) fn format_cb_client_user(tree: &mut FormatTree) -> Option<BString> {
    let user_or_uid = tree.with_target_client(|client| match client.user() {
        Some(user) => Ok(literal_value(user)),
        None => Err(client.peer_uid()),
    })?;
    let uid = match user_or_uid {
        Ok(user) => return Some(user),
        Err(uid) => uid,
    };
    if uid == u32::MAX {
        return None;
    }
    let user = user_name(rustix::process::Uid::from_raw(uid))?;
    tree.borrow()
        .with_clients_mut(|clients| {
            let client = clients.client_mut(tree.target_client_key()?)?;
            Some(literal_value(client.remember_user(user)))
        })
}
/// Port of `format_cb_client_utf8()`; produces `#{client_utf8}` as `1` for UTF-8 support, else `0`.
/// Returns `None` without a target client.
pub(super) fn format_cb_client_utf8(tree: &mut FormatTree) -> Option<BString> {
    client_flag(tree, ClientFlags::UTF8)
}

/// Port of `format_cb_client_width()`; produces `#{client_width}` as terminal width in columns, even before start.
/// Returns `None` without a target client.
pub(super) fn format_cb_client_width(tree: &mut FormatTree) -> Option<BString> {
    tree.with_target_client(|client| {
        let tty = client.tty();
        number_value(
            tty.size()
                .width,
        )
    })?
}

/// Port of `format_cb_client_written()`; produces `#{client_written}` as the byte count written to the client.
/// Returns `None` without a target client.
pub(super) fn format_cb_client_written(tree: &mut FormatTree) -> Option<BString> {
    tree.with_target_client(|client| number_value(client.written()))?
}

/// Port of `format_cb_client_theme()`; produces `#{client_theme}` as `dark` or `light`.
/// Returns `None` without a target client or when its theme is unknown.
pub(super) fn format_cb_client_theme(tree: &mut FormatTree) -> Option<BString> {
    match tree.with_target_client(Client::theme)? {
        ClientTheme::THEME_DARK => {
            return Some(literal_value(b"dark"));
        }
        ClientTheme::THEME_LIGHT => {
            return Some(literal_value(b"light"));
        }
        ClientTheme::THEME_UNKNOWN => return None,
        _ => {}
    }
    None
}
/// Port of `format_cb_client_activity()`; produces `#{client_activity}` as last activity in Unix seconds.
/// Returns `None` without a target client.
pub(super) fn format_cb_client_activity(tree: &mut FormatTree) -> Option<i64> {
    tree.with_target_client(|client| {
        Some(
            client
                .activity_time()
                .as_second(),
        )
    })?
}

/// Port of `format_cb_client_created()`; produces `#{client_created}` as creation time in Unix seconds.
/// Returns `None` without a target client.
pub(super) fn format_cb_client_created(tree: &mut FormatTree) -> Option<i64> {
    tree.with_target_client(|client| {
        Some(
            client
                .creation_time()
                .as_second(),
        )
    })?
}

/// Port of `format_cb_client_mode_format()`; produces `#{client_mode_format}` as the client mode template.
/// Needs no target and shares the template with the mode descriptor.
pub(super) fn format_cb_client_mode_format(_tree: &mut FormatTree) -> Option<BString> {
    Some(literal_value(WINDOW_CLIENT_DEFAULT_FORMAT.as_bytes()))
}

#[cfg(test)]
mod tests {
    use crate::format::test_support::FormatFixture;

    #[test]
    fn unidentified_client_names_expand_safely_to_empty_bytes() {
        use super::format_cb_client_termname;
        use crate::client::test_support::{client, client_registry};

        let fixture = FormatFixture::new();
        let client = fixture
            .clients()
            .borrow()
            .with_clients_mut(|clients| client_registry::insert_client(clients, client::empty()));
        let mut tree = fixture.tree();
        tree.defaults_by_key(Some(client), None, None, None);
        assert_eq!(format_cb_client_termname(&mut tree), None);
        assert_eq!(tree.expand(b"[#{client_name}][#{client_termname}][#{client_tty}]"), b"[][][]");
        assert_eq!(
            tree.expand(b"#{?client_name,yes,no}|#{?client_termname,yes,no}|#{?client_tty,yes,no}"),
            b"no|no|no"
        );
    }

    mod target_reads {
        use super::super::{
            BString, format_cb_client_cell_width, format_cb_client_height, format_cb_client_termfeatures,
            format_cb_client_user, format_cb_window_offset_x,
        };
        use super::FormatFixture;
        use crate::client::test_support::tty::{TermFlags, TtyFlags, client_terminal, term_caps};
        use crate::kernel::client_flags::ClientFlags;
        use crate::kernel::geometry::Size;

        /// C format.c:1541,1616,1783,1801 reads each builtin live, with absent TTY values distinct from width.
        #[test]
        fn client_builtins_remain_live_on_one_tree_across_terminal_startup() {
            use super::super::{
                format_cb_client_cell_height, format_cb_client_colours, format_cb_client_theme,
                format_cb_client_width,
            };
            use crate::kernel::theme::ClientTheme;

            let fixture = FormatFixture::new();
            let clients = fixture
                .clients()
                .borrow();
            crate::config::test_support::install_non_command_defaults(
                fixture
                    .mux()
                    .globals(),
            );
            let mut tree = fixture.tree();
            assert_eq!(format_cb_client_width(&mut tree), None);
            assert_eq!(format_cb_client_theme(&mut tree), None);
            let client = fixture
                .clients()
                .client_with(b"live-\xff", ClientFlags::empty(), None);
            tree.defaults_by_key(Some(client), None, None, None);
            let format = b"#{client_width}|#{client_height}|#{client_cell_width}|#{client_cell_height}|#{client_colours}|#{client_theme}";
            for (width, theme, expected) in [
                (101, ClientTheme::THEME_LIGHT, b"101|||||light".as_slice()),
                (117, ClientTheme::THEME_DARK, b"117|||||dark".as_slice()),
            ] {
                crate::client::ClientAppearance::new(clients.clients(), client).commit_theme(theme);
                clients.with_clients_mut(|clients| {
                    let client = clients
                        .client_mut(client)
                        .unwrap();
                    client
                        .tty_mut()
                        .set_size(
                            Size {
                                width,
                                height: 37,
                            },
                            Size {
                                width: 9,
                                height: 18,
                            },
                        );
                });
                assert_eq!(format_cb_client_height(&mut tree), None);
                assert_eq!(format_cb_client_cell_height(&mut tree), None);
                assert_eq!(format_cb_client_colours(&mut tree), None);
                assert_eq!(tree.expand(format), expected);
            }
            clients.with_clients_mut(|clients| {
                let tty = clients
                    .client_mut(client)
                    .unwrap()
                    .tty_mut();
                let mut term = Box::new(term_caps::unregistered(b"test"));
                term.apply(b"colors=8", false);
                tty.install_term(term);
                tty.insert_flags(TtyFlags::STARTED);
            });
            assert_eq!(tree.expand(format), b"117|37|9|18|8|dark");
            clients.with_clients_mut(|clients| {
                clients
                    .client_mut(client)
                    .unwrap()
                    .tty_mut()
                    .remove_flags(TtyFlags::STARTED)
            });
            assert_eq!(tree.expand(format), b"117|||||dark");
        }

        /// Given reported geometry before startup, when expanded, then only width is available.
        #[test]
        fn unstarted_terminal_reports_width_but_not_terminal_dependent_values() {
            // Given
            let fixture = FormatFixture::new();
            let client = fixture
                .clients()
                .client_with(b"terminal", ClientFlags::empty(), None);
            fixture
                .clients()
                .borrow()
                .with_clients_mut(|clients| {
                    clients
                        .client_mut(client)
                        .unwrap()
                        .tty_mut()
                        .set_size(
                            Size {
                                width: 101,
                                height: 37,
                            },
                            Size {
                                width: 9,
                                height: 18,
                            },
                        );
                });
            let mut tree = fixture.tree();
            tree.defaults_by_key(Some(client), None, None, None);

            // When
            let result = tree.expand(
                b"#{client_width}|#{client_height}|#{client_cell_width}|#{client_cell_height}|#{client_colours}",
            );

            // Then
            assert_eq!(result, b"101||||", "{result:?}");
        }

        /// Given plain colour counts, when read, then the same capability thresholds select 2, 8 or 16.
        #[test]
        fn plain_colour_counts_keep_their_thresholds() {
            // Given
            for (capability, expected) in [
                (b"am".as_slice(), b"2".as_slice()),
                (b"colors=0".as_slice(), b"2".as_slice()),
                (b"colors=7", b"2"),
                (b"colors=8", b"8"),
                (b"colors=15", b"8"),
                (b"colors=16", b"16"),
                (b"colors=256", b"16"),
            ] {
                let fixture = FormatFixture::new();
                let client = fixture
                    .clients()
                    .client_with(b"terminal", ClientFlags::empty(), None);
                let mut term = Box::new(term_caps::unregistered(b"test"));
                term.apply(capability, false);
                fixture
                    .clients()
                    .borrow()
                    .with_clients_mut(|clients| {
                        let tty = clients
                            .client_mut(client)
                            .unwrap()
                            .tty_mut();
                        tty.install_term(term);
                        tty.insert_flags(TtyFlags::STARTED);
                    });
                let mut tree = fixture.tree();
                tree.defaults_by_key(Some(client), None, None, None);

                // When / Then
                assert_eq!(tree.expand(b"#{client_colours}"), expected, "{capability:?}");
            }
        }

        /// Given extended colour flags, when read, then RGB takes priority over 256 colours.
        #[test]
        fn extended_colour_flags_keep_rgb_precedence() {
            use crate::client::test_support::tty::{TerminalFeatures, tty_parse_features};

            // Given
            for (names, capabilities, flags, expected) in [
                (b"256".as_slice(), b"am".as_slice(), TermFlags::COLOURS_256, b"256".as_slice()),
                (b"", b"am:setrgbf=F:setrgbb=B", TermFlags::RGB_COLOURS, b"16777216"),
                (
                    b"256",
                    b"am:setrgbf=F:setrgbb=B",
                    TermFlags::RGB_COLOURS | TermFlags::COLOURS_256,
                    b"16777216",
                ),
            ] {
                let fixture = FormatFixture::new();
                let clients = fixture
                    .clients()
                    .borrow();
                let client = fixture
                    .clients()
                    .client_with(b"terminal", ClientFlags::empty(), None);
                let mut term = Box::new(term_caps::unregistered(b"test"));
                let mut features = TerminalFeatures::empty();
                tty_parse_features(names, b",", &mut features, None);
                term.apply_features(features);
                term.apply(capabilities, true);
                term.apply_overrides(
                    clients
                        .tty()
                        .tparm_variables(),
                    &[],
                );
                assert_eq!(term.flags(), flags, "capability flags for {names:?} {capabilities:?}");
                clients.with_clients_mut(|clients| {
                    let tty = clients
                        .client_mut(client)
                        .unwrap()
                        .tty_mut();
                    tty.install_term(term);
                    tty.insert_flags(TtyFlags::STARTED);
                });
                let mut tree = fixture.tree();
                tree.defaults_by_key(Some(client), None, None, None);

                // When / Then
                assert_eq!(tree.expand(b"#{client_colours}"), expected, "{flags:?}");
            }
        }

        /// Given a cached raw user and excluded terminal features, when read, then user bytes and raw features win.
        #[test]
        fn cached_user_and_raw_features_survive_explicit_exclusions() {
            // Given
            let fixture = FormatFixture::new();
            let client = fixture
                .clients()
                .client_with(b"cached", ClientFlags::empty(), None);
            fixture
                .clients()
                .borrow()
                .with_clients_mut(|clients| {
                    let client = clients
                        .client_mut(client)
                        .unwrap();
                    client.remember_user(BString::from(b"user-\xff"));
                    client_terminal::add_terminal_features(client.terminal_mut(), b"RGB,extkeys,!RGB", b",");
                });
            let mut tree = fixture.tree();
            tree.defaults_by_key(Some(client), None, None, None);

            // When / Then
            assert_eq!(format_cb_client_user(&mut tree), Some(BString::from(b"user-\xff")));
            assert_eq!(format_cb_client_user(&mut tree), Some(BString::from(b"user-\xff")));
            assert_eq!(format_cb_client_termfeatures(&mut tree), Some(BString::from(b"extkeys,RGB")));
        }

        /// Given a flagged client with no started terminal, when builtins read it,
        /// then flags and byte names survive while terminal-dependent values stay absent.
        #[test]
        fn client_flags_and_unstarted_terminal_values_stay_distinct() {
            // Given
            let fixture = FormatFixture::new();
            let client = fixture
                .clients()
                .client_with(
                    b"client-\xff",
                    ClientFlags::CONTROL | ClientFlags::READ_ONLY | ClientFlags::UTF8,
                    None,
                );
            let mut tree = fixture.tree();
            tree.defaults_by_key(Some(client), None, None, None);

            // When / Then
            let format = concat!(
                "#{client_name}|#{client_control_mode}|#{client_readonly}|#{client_utf8}|",
                "#{client_written}|#{client_discarded}|#{client_termname}|#{client_termtype}",
            );
            assert_eq!(tree.expand(format.as_bytes()), b"client-\xff|1|1|1|0|0||");
            assert_eq!(format_cb_client_height(&mut tree), None);
            assert_eq!(format_cb_client_cell_width(&mut tree), None);
            assert_eq!(format_cb_window_offset_x(&mut tree), None);
        }

        /// Given a started terminal with explicit geometry, when callbacks read dimensions,
        /// then cell and terminal dimensions are not confused.
        #[test]
        fn started_terminal_keeps_cell_and_screen_dimensions() {
            // Given
            let fixture = FormatFixture::new();
            let client = fixture
                .clients()
                .client_with(b"terminal", ClientFlags::empty(), None);
            fixture
                .clients()
                .borrow()
                .with_clients_mut(|clients| {
                    let tty = clients
                        .client_mut(client)
                        .unwrap()
                        .tty_mut();
                    tty.insert_flags(TtyFlags::STARTED);
                    tty.set_size(
                        Size {
                            width: 101,
                            height: 37,
                        },
                        Size {
                            width: 9,
                            height: 18,
                        },
                    );
                });
            let mut tree = fixture.tree();
            tree.defaults_by_key(Some(client), None, None, None);

            // When
            let result =
                tree.expand(b"#{client_width}x#{client_height}|#{client_cell_width}x#{client_cell_height}");

            // Then
            assert_eq!(result, b"101x37|9x18", "{result:?}");
        }
    }
}
