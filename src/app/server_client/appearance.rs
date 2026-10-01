use super::*;

pub fn server_client_update_theme_colours(core: &CoreState, client: Option<ClientKey>) {
    let Some(client) = client else { return };
    let option = option_number(core, OptionOwner::Global, b"theme");
    if option == 1 {
        core.with_registry_mut(|registry| {
            let client = registry
                .client_mut(client)
                .expect("theme client disappeared");
            for theme_colour in ThemeColour::ALL {
                client.theme_colours[theme_colour.index()] = Colour::Basic(theme_colour.terminal_colour());
            }
        });
        return;
    }
    let mut tree = FormatTree::new_no_jobs(core, Some(client), None, FORMAT_NONE, FORMAT_NOJOBS);
    tree.defaults(Some(client), None, None, None);
    let (mut theme, background) = core.with_registry(|registry| {
        let client = registry
            .client(client)
            .expect("theme client disappeared");
        (
            client.theme,
            client
                .tty
                .bg,
        )
    });
    if theme == ClientTheme::THEME_UNKNOWN {
        theme = background.map_or(ClientTheme::THEME_UNKNOWN, Colour::background_theme);
    }
    if option == 2 {
        theme = ClientTheme::THEME_LIGHT;
    } else if option == 3 {
        theme = ClientTheme::THEME_DARK;
    }
    for theme_colour in ThemeColour::ALL {
        core.with_registry_mut(|registry| {
            registry
                .client_mut(client)
                .expect("theme client disappeared")
                .theme_colours[theme_colour.index()] = Colour::Default;
        });
        let option_name = theme_colour
            .option_name(theme)
            .to_bytes();
        let value = option_string(core, OptionOwner::Global, option_name);
        let expanded = tree.expand(&value);
        let colour = Colour::try_from(expanded.as_slice());
        // A theme colour cannot be defined as another theme colour.
        if let Ok(colour) = colour
            && !matches!(colour, Colour::Theme(_))
        {
            core.with_registry_mut(|registry| {
                registry
                    .client_mut(client)
                    .expect("theme client disappeared")
                    .theme_colours[theme_colour.index()] = colour;
            });
        }
    }
}

/// Title and theme effects for a registered client, without retaining its storage across callbacks.
pub(super) struct ClientAppearance<'a> {
    core: &'a CoreState,
    key: ClientKey,
}

impl<'a> ClientAppearance<'a> {
    pub(super) fn new(core: &'a CoreState, key: ClientKey) -> Self {
        Self {
            core,
            key,
        }
    }

    /// Expands the session title and emits it only when its raw bytes change.
    pub(super) fn set_title(&self) {
        let core = self.core;
        let session = core.with_registry(|registry| {
            registry
                .client(self.key)
                .expect("title client disappeared")
                .session_key()
                .expect("title client is not attached")
        });
        let template = option_string(core, OptionOwner::Session(session), b"set-titles-string");
        let mut tree = FormatTree::new(core, Some(self.key), None, FORMAT_NONE, 0);
        tree.defaults(Some(self.key), None, None, None);
        let expanded = tree.expand_time(&template);
        let title = BString::from(c_string_bytes(&expanded));
        let terminal_title = core.with_registry_mut(|registry| {
            let client = registry
                .client_mut(self.key)
                .expect("title client disappeared");
            if client
                .title
                .as_deref()
                .map(|title| title.as_slice())
                == Some(title.as_slice())
            {
                return None;
            }
            let title = client
                .title
                .insert(title);
            Some(build_c_string_or_fatal(|writer| writer.bytes(title)))
        });
        if let Some(title) = terminal_title {
            dispatch_client_tty_output(
                core,
                self.key,
                TtyOutputCommand::Status(TtyCode::TTYC_TSL, title.as_bytes()),
            );
        }
    }

    /// Notifies every theme report, but updates colours and redraws only when the theme changes.
    pub(super) fn report_theme(&self, theme: ClientTheme) {
        let core = self.core;
        let theme = if theme == ClientTheme::THEME_LIGHT {
            theme
        } else {
            ClientTheme::THEME_DARK
        };
        let old_theme = core.with_registry_mut(|registry| {
            let client = registry
                .client_mut(self.key)
                .expect("theme client disappeared");
            let old_theme = client.theme;
            client.theme = theme;
            old_theme
        });
        let notification = client_notification(core, self.key);
        Events::new(core).fire(if theme == ClientTheme::THEME_LIGHT {
            Notification::ClientLightTheme(notification)
        } else {
            Notification::ClientDarkTheme(notification)
        });
        let Some(changed) = core.with_registry(|registry| {
            Some(
                registry
                    .client(self.key)?
                    .theme
                    != old_theme,
            )
        }) else {
            return;
        };
        if changed {
            server_client_update_theme_colours(core, Some(self.key));
            let opened = core.with_registry(|registry| {
                registry
                    .client(self.key)
                    .expect("theme client disappeared")
                    .tty
                    .flags
                    .contains(TtyFlags::OPENED)
            });
            if opened {
                dispatch_client_tty_output(core, self.key, TtyOutputCommand::Invalidate);
            }
            core.with_registry_mut(|registry| {
                registry
                    .client_mut(self.key)
                    .expect("theme client disappeared")
                    .request_redraw()
            });
        }
        TtyClient::new(core, self.key).repeat_requests(true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod reports {
        use super::*;

        /// Given an unchanged theme and a stopped terminal, when reported again, then no redraw is requested.
        #[test]
        fn repeated_theme_keeps_existing_colours_and_redraw_flags() {
            // Given
            let core = crate::app::core::test_core();
            let key = crate::control::test_support::queued_client(&core);
            core.with_registry_mut(|registry| {
                let client = registry
                    .client_mut(key)
                    .unwrap();
                client.theme = ClientTheme::THEME_LIGHT;
                client
                    .theme_colours
                    .fill(Colour::Theme(ThemeColour::ALL[0]));
            });

            // When
            ClientAppearance::new(&core, key).report_theme(ClientTheme::THEME_LIGHT);

            // Then
            core.with_registry(|registry| {
                let client = registry
                    .client(key)
                    .unwrap();
                assert_eq!(client.theme, ClientTheme::THEME_LIGHT);
                assert_eq!(client.theme_colours, [Colour::Theme(ThemeColour::ALL[0]); ThemeColour::COUNT]);
                assert!(
                    !client
                        .flags
                        .intersects(ClientFlags::ALL_REDRAW),
                    "repeated report requested redraw"
                );
            });
            core.command_state()
                .discard_global_queue();
        }
    }
}
