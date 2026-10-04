use super::*;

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
        let mut tree = FormatTree::new(core, Some(self.key), None, FormatTag::None, FormatFlags::empty());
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
            Some(build_c_string(|writer| writer.bytes(title)))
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
        let notification = ClientView::new(core, self.key).notification();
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
            ClientView::new(core, self.key).update_theme_colours();
            let opened = core.with_registry(|registry| {
                registry
                    .client(self.key)
                    .expect("theme client disappeared")
                    .tty()
                    .flags()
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

        /// Given the terminal theme option, when refreshed, then all theme colours use their terminal slots.
        #[test]
        fn terminal_theme_selects_basic_colours() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let key = crate::control::test_support::queued_client(&core);
            let definition = crate::config::options::OptionDef::find(b"theme").unwrap();
            core.global_options()
                .borrow_mut()
                .set_default(&core, definition);
            core.global_options()
                .borrow_mut()
                .set_number(b"theme", 1);
            // When
            ClientView::new(&core, key).update_theme_colours();
            // Then
            core.with_registry(|registry| {
                let client = registry
                    .client(key)
                    .unwrap();
                for colour in ThemeColour::ALL {
                    assert_eq!(client.theme_colours[colour.index()], Colour::Basic(colour.terminal_colour()));
                }
            });
        }

        /// Given an unchanged theme and a stopped terminal, when reported again, then no redraw is requested.
        #[test]
        fn repeated_theme_keeps_existing_colours_and_redraw_flags() {
            // Given
            let core = crate::app::core::test_support::test_core();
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
            crate::command::cmd_queue::test_support::drain_global_queue(core);
        }
    }
}
