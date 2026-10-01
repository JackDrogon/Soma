use super::*;

/// The exact screen owner used when a non-pane writer prepares terminal output.
#[derive(Clone, Debug, Default)]
pub(crate) enum WriterTarget {
    #[default]
    Detached,
    PaneBase,
    Mode(PaneKey, ModeInstance),
    Popup(PopupWriterTarget),
}

#[derive(Clone)]
pub(crate) struct PopupWriterTarget {
    target: TtyCommandTarget,
    defaults: Cell,
    palette: Rc<ColourPalette>,
}

impl PopupWriterTarget {
    /// Captures popup drawing state without retaining its owner or the role core.
    pub(crate) fn new(
        client: ClientKey,
        job: JobId,
        defaults: Cell,
        palette: Rc<ColourPalette>,
        borderless: bool,
        position: Point,
    ) -> Self {
        Self {
            target: TtyCommandTarget::Popup {
                client,
                job,
                borderless,
                x: position.x,
                y: position.y,
            },
            defaults,
            palette,
        }
    }

    /// Installs the captured popup style and placement before its callbacks are enabled.
    pub(crate) fn initialize_context(self, context: &mut TtyCommandContext) {
        context.defaults = self.defaults;
        context
            .flags
            .remove(TtyContextFlags::WINDOW_BIGGER);
        context
            .style
            .set_palette_snapshot(self.palette);
        context.target = self.target;
    }
}

impl std::fmt::Debug for PopupWriterTarget {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut debug = formatter.debug_struct("PopupWriterTarget");
        debug.field("target", &self.target);
        debug.field("defaults", &self.defaults);
        debug.finish_non_exhaustive()
    }
}

/// Fills in the `tty_ctx` of a writer that draws somewhere other than a pane.
pub(crate) type InitTtyContext = fn(&CoreState, WriterTarget, &mut TtyCommandContext);

#[cfg(test)]
mod tests {
    use super::*;

    mod popup_context {
        use super::*;
        use crate::terminal::colour::AnsiColour;
        use crate::terminal::input::test_support::PaneFixture;

        /// Given captured popup placement and colours, when installed, then drawing state and other flags survive.
        #[test]
        fn installs_snapshot_without_resetting_drawing_state() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let client = fixture
                .core()
                .with_registry(|registry| registry.client_keys()[0]);
            let job = JobId::new(7).unwrap();
            let mut palette = ColourPalette::default();
            palette.set(1, Some(Colour::Basic(AnsiColour::Red)));
            let defaults = Cell {
                background: Colour::Basic(AnsiColour::Blue),
                ..Cell::default()
            };
            let target = PopupWriterTarget::new(
                client,
                job,
                defaults,
                Rc::new(palette),
                true,
                Point {
                    x: 2,
                    y: 3,
                },
            );
            let mut context = TtyCommandContext::default();
            context
                .flags
                .insert(TtyContextFlags::WINDOW_BIGGER | TtyContextFlags::PANE_OBSCURED);
            let cursor = Point {
                x: 4,
                y: 1,
            };
            context.move_cursor(cursor);

            // When
            target.initialize_context(&mut context);

            // Then
            assert_eq!(
                context.target,
                TtyCommandTarget::Popup {
                    client,
                    job,
                    borderless: true,
                    x: 2,
                    y: 3
                }
            );
            assert_eq!(context.defaults, defaults, "popup default cell changed");
            let palette = context
                .style
                .palette()
                .unwrap();
            assert_eq!(palette.get(Colour::Basic(AnsiColour::Red)), Some(Colour::Basic(AnsiColour::Red)));
            assert_eq!(context.flags, TtyContextFlags::PANE_OBSCURED, "unrelated flags changed");
            assert_eq!(context.cursor(), cursor, "captured drawing cursor was reset");
        }
    }
}
