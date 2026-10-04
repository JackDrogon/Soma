use super::*;
use crate::app::server_actions::ServerActions;

/// APC titles and the terminal's legacy rename strings.
pub(in crate::terminal::input) struct ApcDispatch<'a> {
    parser: &'a mut InputParser,
}

impl<'a> ApcDispatch<'a> {
    pub(in crate::terminal::input) fn new(parser: &'a mut InputParser) -> Self {
        Self {
            parser,
        }
    }

    pub(in crate::terminal::input) fn exit_apc(&mut self, writer: &mut ScreenWriter<'_>) {
        if self
            .parser
            .flags
            .contains(InputFlags::DISCARD)
        {
            return;
        }
        let title = self
            .parser
            .string_buffer
            .as_c_str()
            .to_owned();
        crate::log_debug!("input_exit_apc: \"{}\"", LogBytes(title.to_bytes()));
        OscDispatch::new(self.parser).set_title(writer, title.to_bytes());
    }

    /// The end of a rename string (`ESC k name ST`): names the window if
    /// `allow-rename` is on; an empty name gives it back to `automatic-rename`.
    pub(in crate::terminal::input) fn exit_rename(&mut self, writer: &mut ScreenWriter<'_>) {
        if self
            .parser
            .pane_key()
            .is_none()
        {
            return;
        };
        if self
            .parser
            .flags
            .contains(InputFlags::DISCARD)
        {
            return;
        }
        if self
            .parser
            .option_number(writer.core(), b"allow-rename")
            == 0
        {
            return;
        }
        let name = self
            .parser
            .string_buffer
            .as_c_str()
            .to_owned();
        crate::log_debug!("input_exit_rename: \"{}\"", LogBytes(name.to_bytes()));
        let core = writer.core();
        if !core
            .utf8()
            .is_valid(name.to_bytes())
        {
            return;
        }
        let window = self
            .parser
            .window_key(core)
            .expect("rename pane has a window");
        writer.released(|| {
            if name.is_empty() {
                core.with_registry_mut(|registry| {
                    let options = registry
                        .window_mut(window)
                        .expect("rename window is registered")
                        .options_mut();
                    if options
                        .get_only(b"automatic-rename")
                        .is_some()
                    {
                        // Removing a whole option cannot fail.
                        let _ = options.unset(core, b"automatic-rename", None, None);
                    }
                });
                // The store borrow must end before the owner lookup reborrows this window.
                if option_number(core, OptionOwner::Window(window), b"automatic-rename") == 0 {
                    core.windows()
                        .set_name(window, b"", true);
                }
            } else {
                core.with_registry_mut(|registry| {
                    registry
                        .window_mut(window)
                        .expect("rename window is registered")
                        .options_mut()
                        .set_number(b"automatic-rename", 0);
                });
                core.windows()
                    .set_name(window, name.to_bytes(), true);
            }
            ServerActions::new(core).redraw_window_borders(window);
            ServerActions::new(core).status_window(window);
        });
    }
}
