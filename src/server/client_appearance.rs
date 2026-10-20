use super::ServerBorrow;
use crate::client::ClientAppearance;
use crate::config::options::OptionOwner;
use crate::events::Notification;
use crate::format::{FormatBorrow, FormatTree};
use crate::kernel::model_key::ClientKey;
use crate::kernel::theme::ClientTheme;
use crate::platform::bytes::c_string_bytes;
use crate::tty::{TtyCode, TtyFlags, TtyOutputCommand};
use bstr::BString;

/// Expands the session title and emits it only when its raw bytes change.
/// Port of `server_client_set_title()`. Requires an attached client;
/// time/format expansion precedes the cache commit and terminal title I/O.
pub(crate) fn set_title(server: ServerBorrow<'_>, key: ClientKey) {
    let clients = server.clients();
    let session = clients.with_clients(|clients| {
        let client = clients
            .client(key)
            .expect("title client disappeared");
        client
            .session_key()
            .expect("title client is not attached")
    });
    let template = clients
        .options()
        .at(OptionOwner::Session(session))
        .string(b"set-titles-string");
    FormatTree::with_client_title(server.formats(), key, &template, |expanded| {
        let title = BString::from(c_string_bytes(&expanded));
        let terminal_title = server
            .ui()
            .with_client_view_mut(key, |view| view.commit_title(title))
            .expect("title client disappeared");
        let Some(terminal_title) = terminal_title else {
            return;
        };
        clients
            .output()
            .send(key, TtyOutputCommand::Status(TtyCode::TTYC_TSL, terminal_title.as_bytes()));
    });
}

/// Copies the active pane's progress state and emits terminal progress only on change.
/// Port of `server_client_set_progress_bar()`; output follows the cache commit.
pub(crate) fn set_progress_bar(server: ServerBorrow<'_>, key: ClientKey) {
    let client_inputs = server.clients();
    let mux = server.mux();
    // Step 1: sample and commit in mux → client → presentation → screen borrow order.
    let progress = client_inputs.with_registry_and_clients(|models, clients| {
        let window = clients.client_current_window(models, key)?;
        server
            .ui()
            .with_client_view_mut(key, |view| {
                let screens = mux
                    .screens()
                    .borrow();
                let progress = screens
                    .get(window.active_key()?)?
                    .base()
                    .progress_bar();
                let cached = view.progress_bar();
                if progress.state == cached.state && progress.progress == cached.progress {
                    return None;
                }
                view.set_progress_bar(progress);
                Some(progress)
            })?
    });
    // Step 2: terminal dispatch runs without any store guard.
    if let Some(progress) = progress {
        client_inputs
            .output()
            .send(key, TtyOutputCommand::Progress(&progress));
    }
}

/// Notifies every theme report, but updates colours and redraws only when the theme changes.
/// Port of `server_client_report_theme()`. Non-light reports normalize to
/// dark; notification callbacks may remove the client, so state is rechecked
/// before terminal invalidation and request repetition.
pub fn report_theme(server: ServerBorrow<'_>, key: ClientKey, theme: ClientTheme) {
    let clients = server.clients();
    let appearance = ClientAppearance::new(clients.clients(), key);
    let theme = if theme == ClientTheme::THEME_LIGHT {
        theme
    } else {
        ClientTheme::THEME_DARK
    };
    let old_theme = appearance.commit_theme(theme);
    let notification = crate::server::client_notification(server, key);
    crate::server::event_dispatch::fire(
        server,
        if theme == ClientTheme::THEME_LIGHT {
            Notification::ClientLightTheme(notification)
        } else {
            Notification::ClientDarkTheme(notification)
        },
    );
    let Some(changed) = appearance.theme_changed(old_theme) else {
        return;
    };
    if changed {
        update_theme_colours(server.formats(), key);
        let opened = clients.with_clients(|clients| {
            let client = clients
                .client(key)
                .expect("theme client disappeared");
            client
                .tty()
                .flags()
                .contains(TtyFlags::OPENED)
        });
        if opened {
            clients
                .output()
                .send(key, TtyOutputCommand::Invalidate);
        }
        clients.with_clients_mut(|clients| {
            clients
                .client_mut(key)
                .expect("theme client disappeared")
                .request_redraw()
        });
    }
    crate::server::client_terminal::repeat_requests(server, key, true);
}

/// Resolves theme formats without keeping client storage borrowed across expansion.
/// Ports `server_client_update_theme_colours()`; explicit theme options override background preference.
pub(crate) fn update_theme_colours(borrow: FormatBorrow<'_>, key: ClientKey) {
    let option = borrow
        .options(OptionOwner::Global)
        .number(b"theme");
    if option == 1 {
        ClientAppearance::new(
            borrow
                .clients()
                .clients(),
            key,
        )
        .use_terminal_colours();
        return;
    }
    FormatTree::update_client_theme_colours(borrow, key, option);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::test_support::with_appearance;
    use crate::events::{Events, probe};
    use crate::kernel::{
        client_flags::ClientFlags,
        colour::{Colour, ThemeColour},
    };
    use crate::platform::bytes::build_c_string;
    use bstr::BStr;

    /// C format.c:1699 prints raw identify features even when tty-features.c:437 records an explicit exclusion.
    #[test]
    fn raw_feature_formats_do_not_apply_the_terminal_exclusion_mask() {
        use crate::client::test_support::register_test_client;
        use crate::format::{FormatFlags, FormatTag, FormatTree};
        use crate::tty::features::{TerminalFeatures, tty_parse_features};

        let core = crate::app::core::test_support::test_core();
        let key = register_test_client(&core, b"excluded-feature");
        let mut rgb = TerminalFeatures::empty();
        tty_parse_features(b"RGB", b",", &mut rgb, None);
        core.client_borrow()
            .with_clients_mut(|clients| {
                let client = clients
                    .client_mut(key)
                    .unwrap();
                client
                    .terminal_mut()
                    .add_terminal_features(b"RGB@", b",");
                client
                    .terminal_mut()
                    .add_features(rgb);
                assert_eq!(client.term_features(), rgb);
                assert_eq!(client.effective_features(), TerminalFeatures::empty());
            });
        let mut tree =
            FormatTree::new_no_jobs(core.format_borrow(), None, None, FormatTag::None, FormatFlags::NO_JOBS);
        tree.defaults_by_key(Some(key), None, None, None);
        assert_eq!(tree.expand(b"#{client_termfeatures}|#{I/f:RGB}"), b"RGB|");
        core.client_borrow()
            .with_clients_mut(|clients| {
                let client = clients
                    .client_mut(key)
                    .unwrap();
                let mut term = Box::new(crate::tty::term::TermCaps::new(b"excluded", None));
                term.apply_features(client.effective_features());
                client
                    .tty_mut()
                    .install_term(term);
            });
        assert_eq!(tree.expand(b"#{client_termfeatures}|#{I/f:RGB}"), b"RGB|0");
    }

    /// C server-client.c:2508-2519 commits and emits the cached title; formatting needs no client pin.
    #[test]
    fn title_output_and_cache_leave_client_pins_unchanged() {
        use crate::client::test_support::register_test_client_with_session;
        use crate::command::test_support::{initialize_options, insert_session};
        use crate::format::FormatTree;
        use crate::tty::term::TermCaps;
        use crate::tty::test_support::tty_bytes;

        let core = crate::app::core::test_support::test_core();
        initialize_options(&core);
        let session = core
            .mux_borrow()
            .with_registry_mut(|registry| insert_session(registry, b"title", 0, 0));
        let key = register_test_client_with_session(&core, b"client-\xff", session);
        let template = b"title-#{client_name}";
        core.mux_borrow()
            .with_registry_mut(|registry| {
                registry
                    .session_mut(session)
                    .unwrap()
                    .options_mut()
                    .set_string(b"set-titles-string", template, false);
            });
        let clients = core.client_borrow();
        clients.with_clients_mut(|clients| {
            let mut term = Box::new(TermCaps::new(b"title", None));
            term.apply(b"tsl=[:fsl=]", false);
            clients
                .client_mut(key)
                .unwrap()
                .tty_mut()
                .install_term(term);
        });
        set_title(core.server_borrow(), key);
        assert_eq!(tty_bytes(&core, key), b"[title-client-\xff]");
        assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(1));

        FormatTree::with_client_title(core.format_borrow(), key, template, |expanded| {
            assert_eq!(expanded, b"title-client-\xff");
            assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(1));
            let title = with_appearance(&core, key, |appearance| {
                let title = appearance.set_title(expanded);
                build_c_string(|message| message.bytes(title))
            });
            clients
                .output()
                .send(key, TtyOutputCommand::Status(TtyCode::TTYC_TSL, title.as_bytes()));
            assert_eq!(tty_bytes(&core, key), b"[title-client-\xff]");
            clients.with_clients(|clients| {
                assert_eq!(clients.client_pins(key), Some(1));
            });
            with_appearance(&core, key, |appearance| {
                assert_eq!(appearance.title(), Some(BStr::new(b"title-client-\xff")));
            });
        });
        assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(1));
        set_title(core.server_borrow(), key);
        assert_eq!(
            clients.with_clients(|clients| clients
                .client(key)
                .unwrap()
                .tty()
                .output_len()),
            0
        );
    }

    /// C server-client.c:1193-1204 resets each colour before expansion and commits it before the next colour.
    #[test]
    fn theme_colour_expansion_observes_the_incremental_palette() {
        use crate::client::test_support::register_test_client;
        use crate::command::test_support::initialize_options;
        use crate::kernel::colour::AnsiColour;

        let core = crate::app::core::test_support::test_core();
        initialize_options(&core);
        let key = register_test_client(&core, b"theme-order");
        let globals = core
            .mux_borrow()
            .globals();
        globals
            .global_options()
            .borrow_mut()
            .set_number(b"theme", 3);
        let clients = core.client_borrow();
        clients.with_clients_mut(|clients| {
            clients
                .client_mut(key)
                .unwrap()
                .set_theme_colours([Colour::Basic(AnsiColour::Red); ThemeColour::COUNT]);
        });
        let palette_reads: String = ThemeColour::ALL
            .into_iter()
            .map(|colour| format!("#{{c/f:{}}}", Colour::Theme(colour)))
            .collect();
        for colour in ThemeColour::ALL {
            let expected: String = ThemeColour::ALL
                .into_iter()
                .map(|slot| {
                    match slot
                        .index()
                        .cmp(&colour.index())
                    {
                        std::cmp::Ordering::Less => "\x1b[32m",
                        std::cmp::Ordering::Equal => "\x1b[39m",
                        std::cmp::Ordering::Greater => "\x1b[31m",
                    }
                })
                .collect();
            let template = format!("#{{?#{{==:{palette_reads},{expected}}},green,invalid}}");
            globals
                .global_options()
                .borrow_mut()
                .set_string(
                    colour
                        .option_name(ClientTheme::THEME_DARK)
                        .to_bytes(),
                    template.as_bytes(),
                    false,
                );
        }
        update_theme_colours(core.format_borrow(), key);
        assert_eq!(
            clients.with_clients(|clients| *clients
                .client(key)
                .unwrap()
                .theme_colours()),
            [Colour::Basic(AnsiColour::Green); ThemeColour::COUNT]
        );

        for colour in ThemeColour::ALL {
            let value = match colour {
                ThemeColour::Black => b"#(printf forbidden)".as_slice(),
                ThemeColour::White => b"themered",
                _ => b"green",
            };
            globals
                .global_options()
                .borrow_mut()
                .set_string(
                    colour
                        .option_name(ClientTheme::THEME_DARK)
                        .to_bytes(),
                    value,
                    false,
                );
        }
        update_theme_colours(core.format_borrow(), key);
        clients.with_clients(|clients| {
            let colours = clients
                .client(key)
                .unwrap()
                .theme_colours();
            assert_eq!(colours[ThemeColour::Black.index()], Colour::Default);
            assert_eq!(colours[ThemeColour::White.index()], Colour::Default);
        });
        assert_eq!(
            core.format_borrow()
                .jobs()
                .with_registry(|jobs| jobs
                    .format_job_keys_all()
                    .count()),
            0
        );
    }

    mod reports {
        use super::*;
        use crate::command::test_support::drain_global_queue;

        /// C server-client.c:3169 publishes every repeated theme report before deciding not to redraw.
        #[test]
        fn repeated_theme_notices_read_the_committed_theme_without_requesting_redraw() {
            use std::cell::Cell;
            use std::rc::Rc;

            let core = crate::app::core::test_support::test_core();
            let key = crate::control::test_support::queued_client(&core);
            core.client_borrow()
                .with_clients_mut(|clients| {
                    clients
                        .client_mut(key)
                        .unwrap()
                        .set_theme(ClientTheme::THEME_LIGHT);
                });
            let notices = Rc::new(Cell::new(0));
            let sink = Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .add_sink(
                b"client-light-theme",
                probe::sink({
                    let notices = Rc::clone(&notices);
                    move |event| {
                        let clients = event
                            .server()
                            .clients();
                        clients.with_clients(|clients| {
                            let client = clients
                                .client(key)
                                .unwrap();
                            assert_eq!(client.theme(), ClientTheme::THEME_LIGHT);
                            assert!(
                                !client
                                    .flags()
                                    .intersects(ClientFlags::ALL_REDRAW)
                            );
                        });
                        notices.set(notices.get() + 1);
                    }
                }),
            );
            for expected in 1..=2 {
                report_theme(core.server_borrow(), key, ClientTheme::THEME_LIGHT);
                assert_eq!(notices.get(), expected);
                core.client_borrow()
                    .with_clients(|clients| {
                        assert!(
                            !clients
                                .client(key)
                                .unwrap()
                                .flags()
                                .intersects(ClientFlags::ALL_REDRAW)
                        )
                    });
            }
            Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .remove_sink(sink);
            drain_global_queue(core);
        }

        /// Given the terminal theme option, when refreshed, then all theme colours use their terminal slots.
        #[test]
        fn terminal_theme_selects_basic_colours() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let key = crate::control::test_support::queued_client(&core);
            let definition = crate::config::options::OptionDef::find(b"theme").unwrap();
            let globals = core
                .mux_borrow()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_default(definition, None);
            globals
                .global_options()
                .borrow_mut()
                .set_number(b"theme", 1);
            // When
            update_theme_colours(core.format_borrow(), key);
            // Then
            core.client_borrow()
                .with_clients(|clients| {
                    let client = clients
                        .client(key)
                        .unwrap();
                    for colour in ThemeColour::ALL {
                        assert_eq!(
                            client.theme_colours()[colour.index()],
                            Colour::Basic(colour.terminal_colour())
                        );
                    }
                });
        }

        /// Given an unchanged theme and a stopped terminal, when reported again, then no redraw is requested.
        #[test]
        fn repeated_theme_keeps_existing_colours_and_redraw_flags() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let key = crate::control::test_support::queued_client(&core);
            core.client_borrow()
                .with_clients_mut(|clients| {
                    let client = clients
                        .client_mut(key)
                        .unwrap();
                    client.set_theme(ClientTheme::THEME_LIGHT);
                    client.set_theme_colours([Colour::Theme(ThemeColour::ALL[0]); ThemeColour::COUNT]);
                });

            // When
            report_theme(core.server_borrow(), key, ClientTheme::THEME_LIGHT);

            // Then
            core.client_borrow()
                .with_clients(|clients| {
                    let client = clients
                        .client(key)
                        .unwrap();
                    assert_eq!(client.theme(), ClientTheme::THEME_LIGHT);
                    assert_eq!(
                        client.theme_colours(),
                        &[Colour::Theme(ThemeColour::ALL[0]); ThemeColour::COUNT]
                    );
                    assert!(
                        !client
                            .flags()
                            .intersects(ClientFlags::ALL_REDRAW),
                        "repeated report requested redraw"
                    );
                });
            drain_global_queue(core);
        }
    }
}
