use super::*;

fn client_flag(tree: &FormatTree, flag: crate::app::server_client::ClientFlags) -> Option<BString> {
    number_value(tree.with_target_client(|client| {
        client
            .flags()
            .intersects(flag)
    })? as u8)
}

pub(super) fn format_cb_window_bigger(tree: &mut FormatTree) -> Option<BString> {
    let (bigger, _) = tree.with_target_client(|client| {
        client
            .tty()
            .window_view()
    })?;
    Some(bool_value(bigger))
}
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

pub(super) fn format_cb_client_cell_height(tree: &mut FormatTree) -> Option<BString> {
    tree.with_target_client(|client| {
        let tty = client.tty();
        if !tty
            .flags()
            .contains(TtyFlags::STARTED)
        {
            return None;
        }
        number_value(
            tty.cell_pixels()
                .height,
        )
    })?
}
pub(super) fn format_cb_client_cell_width(tree: &mut FormatTree) -> Option<BString> {
    tree.with_target_client(|client| {
        let tty = client.tty();
        if !tty
            .flags()
            .contains(TtyFlags::STARTED)
        {
            return None;
        }
        number_value(
            tty.cell_pixels()
                .width,
        )
    })?
}
pub(super) fn format_cb_client_colours(tree: &mut FormatTree) -> Option<BString> {
    tree.with_target_client(|client| {
        let tty = client.tty();
        if !tty
            .flags()
            .contains(TtyFlags::STARTED)
        {
            return None;
        }
        let term = tty.term();
        let colours = if term
            .flags()
            .contains(TermFlags::RGB_COLOURS)
        {
            16_777_216
        } else if term
            .flags()
            .contains(TermFlags::COLOURS_256)
        {
            256
        } else {
            match term.number(TtyCode::TTYC_COLORS) {
                None | Some(0..=7) => 2,
                Some(8..=15) => 8,
                Some(_) => 16,
            }
        };
        number_value(colours)
    })?
}
pub(super) fn format_cb_client_control_mode(tree: &mut FormatTree) -> Option<BString> {
    client_flag(tree, crate::app::server_client::ClientFlags::CONTROL)
}

pub(super) fn format_cb_client_discarded(tree: &mut FormatTree) -> Option<BString> {
    tree.with_target_client(|client| number_value(client.discarded()))?
}

pub(super) fn format_cb_client_flags(ft: &mut FormatTree) -> Option<BString> {
    ft.with_target_client(|client| literal_value(&client.flags_text()))
}
pub(super) fn format_cb_client_height(tree: &mut FormatTree) -> Option<BString> {
    tree.with_target_client(|client| {
        let tty = client.tty();
        if !tty
            .flags()
            .contains(TtyFlags::STARTED)
        {
            return None;
        }
        number_value(
            tty.size()
                .height,
        )
    })?
}
pub(super) fn format_cb_client_key_table(tree: &mut FormatTree) -> Option<BString> {
    tree.with_target_client(|client| {
        let key_table = client
            .key_table_ref()
            .expect("active client has a key table");
        Some(literal_value(
            key_table
                .table()
                .name(),
        ))
    })?
}

pub(super) fn format_cb_client_last_session(tree: &mut FormatTree) -> Option<BString> {
    let key = tree.with_target_client(Client::last_session_key)??;
    tree.core()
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
pub(super) fn format_cb_client_name(tree: &mut FormatTree) -> Option<BString> {
    tree.with_target_client(|client| Some(literal_value(client.name())))?
}

pub(super) fn format_cb_client_pid(tree: &mut FormatTree) -> Option<BString> {
    tree.with_target_client(|client| {
        number_value(i64::from(
            client
                .pid()
                .as_raw(),
        ))
    })?
}

pub(super) fn format_cb_client_prefix(tree: &mut FormatTree) -> Option<BString> {
    let (session, table) = tree.with_target_client(|client| {
        let key_table = client
            .key_table_ref()
            .expect("active client has a key table");
        (client.session_key(), key_table.clone())
    })?;
    let name = match session {
        Some(session) => tree
            .core()
            .options(OptionOwner::Session(session))
            .string(b"key-table"),
        None => BString::default(),
    };
    let name = if name.is_empty() {
        b"root".as_slice()
    } else {
        name.as_slice()
    };
    Some(bool_value(
        table
            .table()
            .name()
            != name,
    ))
}
pub(super) fn format_cb_client_readonly(tree: &mut FormatTree) -> Option<BString> {
    client_flag(tree, crate::app::server_client::ClientFlags::READ_ONLY)
}

pub(super) fn format_cb_client_session(tree: &mut FormatTree) -> Option<BString> {
    let key = tree.with_target_client(Client::session_key)?;
    tree.with_model(key, ModelRegistry::session, |session| literal_value(session.name()))
}
pub(super) fn format_cb_client_termfeatures(tree: &mut FormatTree) -> Option<BString> {
    tree.with_target_client(|client| {
        Some(
            tty_get_features(client.term_features())
                .into_bytes()
                .into(),
        )
    })?
}

pub(super) fn format_cb_client_termname(tree: &mut FormatTree) -> Option<BString> {
    tree.with_target_client(|client| {
        let term_name = client
            .term_name()
            .map_or(b"".as_slice(), AsRef::as_ref);
        Some(literal_value(term_name))
    })?
}

pub(super) fn format_cb_client_termtype(tree: &mut FormatTree) -> Option<BString> {
    tree.with_target_client(|client| {
        let term_type = client
            .term_type()
            .map_or(b"".as_slice(), AsRef::as_ref);
        Some(literal_value(term_type))
    })?
}

pub(super) fn format_cb_client_tty(tree: &mut FormatTree) -> Option<BString> {
    tree.with_target_client(|client| Some(literal_value(client.tty_name())))?
}

pub(super) fn format_cb_client_uid(tree: &mut FormatTree) -> Option<BString> {
    let uid = tree.with_target_client(Client::peer_uid)?;
    if uid != u32::MAX {
        return number_value(i64::from(uid));
    }
    None
}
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
    tree.core()
        .with_registry_mut(|registry| {
            let client = registry.client_mut(tree.target_client_key()?)?;
            Some(literal_value(client.remember_user(user)))
        })
}
pub(super) fn format_cb_client_utf8(tree: &mut FormatTree) -> Option<BString> {
    client_flag(tree, crate::app::server_client::ClientFlags::UTF8)
}

pub(super) fn format_cb_client_width(tree: &mut FormatTree) -> Option<BString> {
    tree.with_target_client(|client| {
        let tty = client.tty();
        number_value(
            tty.size()
                .width,
        )
    })?
}

pub(super) fn format_cb_client_written(tree: &mut FormatTree) -> Option<BString> {
    tree.with_target_client(|client| number_value(client.written()))?
}

pub(super) fn format_cb_client_theme(tree: &mut FormatTree) -> Option<BString> {
    match tree.with_target_client(Client::theme)? {
        crate::app::server_client::ClientTheme::THEME_DARK => {
            return Some(literal_value(b"dark"));
        }
        crate::app::server_client::ClientTheme::THEME_LIGHT => {
            return Some(literal_value(b"light"));
        }
        crate::app::server_client::ClientTheme::THEME_UNKNOWN => return None,
        _ => {}
    }
    None
}
pub(super) fn format_cb_client_activity(tree: &mut FormatTree) -> Option<i64> {
    tree.with_target_client(|client| {
        Some(
            client
                .activity_time()
                .as_second(),
        )
    })?
}

pub(super) fn format_cb_client_created(tree: &mut FormatTree) -> Option<i64> {
    tree.with_target_client(|client| {
        Some(
            client
                .creation_time()
                .as_second(),
        )
    })?
}

pub(super) fn format_cb_client_mode_format(_ft: &mut FormatTree) -> Option<BString> {
    Some(literal_value(
        WINDOW_CLIENT_MODE
            .default_format?
            .to_bytes(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::server_client::ClientFlags;
    use crate::app::server_client::test_support::register_test_client_with_flags;

    mod target_reads {
        use super::*;

        /// Given reported geometry before startup, when expanded, then only width is available.
        #[test]
        fn unstarted_terminal_reports_width_but_not_terminal_dependent_values() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let client = register_test_client_with_flags(&core, b"terminal", ClientFlags::empty());
            core.with_registry_mut(|registry| {
                registry
                    .client_mut(client)
                    .unwrap()
                    .tty_mut()
                    .set_size(
                        crate::geometry::Size {
                            width: 101,
                            height: 37,
                        },
                        crate::geometry::Size {
                            width: 9,
                            height: 18,
                        },
                    );
            });
            let mut tree = crate::format::test_support::tree(&core);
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
            use crate::terminal::tty_term::TermCaps;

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
                let core = crate::app::core::test_support::test_core();
                let client = register_test_client_with_flags(&core, b"terminal", ClientFlags::empty());
                let mut term = Box::new(TermCaps::new(None, b"test", None));
                term.apply(capability, false);
                core.with_registry_mut(|registry| {
                    let tty = registry
                        .client_mut(client)
                        .unwrap()
                        .tty_mut();
                    tty.install_term(term);
                    tty.insert_flags(TtyFlags::STARTED);
                });
                let mut tree = crate::format::test_support::tree(&core);
                tree.defaults_by_key(Some(client), None, None, None);

                // When / Then
                assert_eq!(tree.expand(b"#{client_colours}"), expected, "{capability:?}");
            }
        }

        /// Given extended colour flags, when read, then RGB takes priority over 256 colours.
        #[test]
        fn extended_colour_flags_keep_rgb_precedence() {
            use crate::terminal::tty_features::{TerminalFeatures, tty_parse_features};
            use crate::terminal::tty_term::TermCaps;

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
                let core = crate::app::core::test_support::test_core();
                let client = register_test_client_with_flags(&core, b"terminal", ClientFlags::empty());
                let mut term = Box::new(TermCaps::new(None, b"test", None));
                let mut features = TerminalFeatures::empty();
                tty_parse_features(names, b",", &mut features, None);
                term.apply_features(features);
                term.apply(capabilities, true);
                term.apply_overrides(core.tparm_variables(), &[]);
                assert_eq!(term.flags(), flags, "capability flags for {names:?} {capabilities:?}");
                core.with_registry_mut(|registry| {
                    let tty = registry
                        .client_mut(client)
                        .unwrap()
                        .tty_mut();
                    tty.install_term(term);
                    tty.insert_flags(TtyFlags::STARTED);
                });
                let mut tree = crate::format::test_support::tree(&core);
                tree.defaults_by_key(Some(client), None, None, None);

                // When / Then
                assert_eq!(tree.expand(b"#{client_colours}"), expected, "{flags:?}");
            }
        }

        /// Given a cached raw user and excluded terminal features, when read, then user bytes and raw features win.
        #[test]
        fn cached_user_and_raw_features_survive_explicit_exclusions() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let client = register_test_client_with_flags(&core, b"cached", ClientFlags::empty());
            core.with_registry_mut(|registry| {
                let client = registry
                    .client_mut(client)
                    .unwrap();
                client.remember_user(BString::from(b"user-\xff"));
                client.add_terminal_features(b"RGB,extkeys,!RGB", b",");
            });
            let mut tree = crate::format::test_support::tree(&core);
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
            let core = crate::app::core::test_support::test_core();
            let client = register_test_client_with_flags(
                &core,
                b"client-\xff",
                ClientFlags::CONTROL | ClientFlags::READ_ONLY | ClientFlags::UTF8,
            );
            let mut tree = crate::format::test_support::tree(&core);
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
            let core = crate::app::core::test_support::test_core();
            let client = register_test_client_with_flags(&core, b"terminal", ClientFlags::empty());
            core.with_registry_mut(|registry| {
                let tty = registry
                    .client_mut(client)
                    .unwrap()
                    .tty_mut();
                tty.insert_flags(TtyFlags::STARTED);
                tty.set_size(
                    crate::geometry::Size {
                        width: 101,
                        height: 37,
                    },
                    crate::geometry::Size {
                        width: 9,
                        height: 18,
                    },
                );
            });
            let mut tree = crate::format::test_support::tree(&core);
            tree.defaults_by_key(Some(client), None, None, None);

            // When
            let result =
                tree.expand(b"#{client_width}x#{client_height}|#{client_cell_width}x#{client_cell_height}");

            // Then
            assert_eq!(result, b"101x37|9x18", "{result:?}");
        }
    }
}
