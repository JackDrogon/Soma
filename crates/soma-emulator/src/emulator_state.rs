use std::cell::{Cell, RefCell};

use soma_deadline::deadline_owner::{DeadlineOwner, InputDeadlineOwner};
use soma_deadline::deadline_state::DeadlineState;
use soma_kernel::input_limit::INPUT_BUF_DEFAULT_SIZE;
use soma_runtime::deadlines::DeadlineDispatchOrder;

use crate::emulator_settings::EmulatorSettings;
use crate::input::input_contexts::InputContexts;
use crate::input::parser::input_parser::InputParser;

/// Role-owned parsers, their buffer-size policy, stable identities and unwind-safe dispatch leases.
pub struct EmulatorState {
    input_contexts: RefCell<InputContexts>,
    next_input_owner: Cell<u64>,
    input_buffer_size: Cell<usize>,
    settings: Cell<EmulatorSettings>,
}

/// Returns a dispatched parser even when its callback unwinds.
struct InputParserLease<'a> {
    state: &'a EmulatorState,
    owner: InputDeadlineOwner,
    parser: Option<Box<InputParser>>,
}

impl EmulatorState {
    /// The next parser identity, including registrations that have already been released.
    #[cfg(test)]
    pub(crate) fn next_input_owner(&self) -> u64 {
        self.next_input_owner
            .get()
    }

    /// Starts an empty role-local parser registry with the default byte limit and owner numbering at one.
    pub fn new(settings: EmulatorSettings) -> Self {
        Self {
            input_contexts: RefCell::new(InputContexts::default()),
            next_input_owner: Cell::new(1),
            input_buffer_size: Cell::new(INPUT_BUF_DEFAULT_SIZE),
            settings: Cell::new(settings),
        }
    }

    /// Copies the maintained global policies without reading configuration or borrowing a registry.
    pub fn settings(&self) -> EmulatorSettings {
        self.settings
            .get()
    }

    /// Replaces global policies after a committed configuration change, before parsing resumes.
    pub fn set_settings(&self, settings: EmulatorSettings) {
        self.settings
            .set(settings);
    }

    /// Maximum logical allocation in bytes permitted by future parser string-buffer growth.
    pub(crate) fn input_buffer_size(&self) -> usize {
        self.input_buffer_size
            .get()
    }

    /// Updates the growth limit in bytes without resizing existing parser allocations.
    pub(crate) fn set_input_buffer_size(&self, buffer_size: usize) {
        self.input_buffer_size
            .set(buffer_size);
    }

    /// Registers one live parser and allocates its stable deadline identity and ranks.
    /// The owner sequence starts at 1 and cannot run out within a process lifetime.
    pub(crate) fn register_input_context(
        &self,
        context: Box<InputParser>,
        deadlines: &DeadlineState,
    ) -> (InputDeadlineOwner, [DeadlineDispatchOrder; 2]) {
        let value = self
            .next_input_owner
            .get();
        let owner = InputDeadlineOwner::new(value).expect("input owners start at 1");
        let orders = [deadlines.new_deadline_order(), deadlines.new_deadline_order()];
        self.input_contexts
            .borrow_mut()
            .register(owner, context);
        self.next_input_owner
            .set(value + 1);
        (owner, orders)
    }

    /// Moves one live parser into dispatch without retaining the input registry borrow.
    /// Returns `None` for an unregistered owner. The lease restores the parser even on unwind;
    /// dispatch must not remove or recursively borrow that same parser.
    pub fn with_input_parser<R>(
        &self,
        owner: InputDeadlineOwner,
        access: impl FnOnce(&mut InputParser) -> R,
    ) -> Option<R> {
        let parser = self
            .input_contexts
            .borrow_mut()
            .take(owner)?;
        let mut lease = InputParserLease {
            state: self,
            owner,
            parser: Some(parser),
        };
        Some(access(
            lease
                .parser
                .as_deref_mut()
                .expect("lease holds the parser until drop"),
        ))
    }

    /// Disarms and transfers a live registration to its lease's explicit release operation.
    /// The registry borrow ends before the caller unlinks client requests or stops synchronized output.
    ///
    /// # Panics
    /// Panics if the registration is missing or being dispatched; dispatch retains and restores its parser.
    pub(crate) fn take_input_context(
        &self,
        owner: InputDeadlineOwner,
        deadlines: &DeadlineState,
    ) -> Box<InputParser> {
        // Step 1: disarm before removing the registration, including when dispatch rejects removal.
        deadlines
            .records()
            .borrow_mut()
            .remove_owner(DeadlineOwner::Input(owner));
        // Step 2: transfer ownership without running cross-store teardown under the registry borrow.
        self.input_contexts
            .borrow_mut()
            .remove(owner)
            .expect("released input parser is registered")
    }
}

impl Drop for InputParserLease<'_> {
    /// Restores the dispatched parser after releasing the callback's mutable parser reference.
    fn drop(&mut self) {
        self.state
            .input_contexts
            .borrow_mut()
            .restore(
                self.owner,
                self.parser
                    .take()
                    .expect("drop restores the parser once"),
            );
    }
}

#[cfg(test)]
mod tests {
    use soma_kernel::geometry::{Point, Size};
    use soma_kernel::model_key::PaneKey;

    use crate::drawing_context::{DrawingContext, DrawingTarget};
    use crate::input::parser::input_parser::InputOwner;
    use crate::input::parser::input_parser_handle::InputParserHandle;
    use crate::screen_output::{DrawingRanges, Redraw, ScreenOutput, ScreenOutputCommand};
    use crate::screen_write::writer_screen::WriterScreen;
    use crate::test_fixtures::fixture::EmulatorFixture;
    use crate::test_fixtures::input::parser_count;
    use crate::writer_dispatch_state::WriterDispatchState;

    /// Pane and standalone parsers mutate their own palettes without sharing registration lifetime.
    #[test]
    fn osc4_sets_owner_palette() {
        use std::cell::RefCell;
        use std::rc::Rc;

        use soma_kernel::colour::colour::Colour;
        use soma_kernel::colour::colour_palette::ColourPalette;
        use soma_kernel::model_key::WindowKey;
        use soma_kernel::pane_id::PaneId;
        use soma_runtime::runtime_startup;
        use soma_slots::slot_map::SlotMap;

        use crate::input::parser::pane;
        use crate::input_effects::InputEffects;
        use crate::pane_facts::PaneFacts;
        use crate::screen::screen::Screen;
        use crate::screen_write::target::WriterTarget;

        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = EmulatorFixture::new();
        let pane = fixture.register_pane();
        let pane_parser =
            fixture.with_paneless_input(|input| InputParserHandle::new(input, InputOwner::Pane(pane)));
        let bytes = b"\x1b]4;1;rgb:ff/00/00\x1b\\";
        fixture
            .screens()
            .with_pane_mut(pane, |screens| {
                screens
                    .base_mut()
                    .init(fixture.screen_resources(), 20, 5, 0);
                assert!(
                    screens
                        .install_input_parser(pane_parser)
                        .is_none()
                );
            })
            .unwrap();
        let mut windows = SlotMap::<WindowKey, ()>::new();
        let size = Size {
            width: 20,
            height: 5,
        };
        let facts = PaneFacts {
            id: PaneId::new(0),
            position: Point::default(),
            size,
            window_size: size,
            window: windows.insert(()),
            window_pixels: Size::default(),
            scrollbar_visible: false,
            scrollbar_overlay: false,
            mode_active: false,
        };
        fixture.with_input_output(&NoClientOutput, |input| {
            assert_eq!(
                pane::input_parse_buffer(input, pane, facts.id, bytes, facts, &mut InputEffects::new()),
                (bytes.len(), None)
            );
        });
        fixture
            .screens()
            .with_pane(pane, |screens| {
                assert_eq!(
                    screens
                        .colour_palette()
                        .get(Colour::Palette(1)),
                    Some(Colour::Rgb(0xff, 0, 0)),
                    "pane palette did not receive OSC 4"
                );
            })
            .unwrap();

        // The parser and this assertion share the standalone palette to observe the real mutation.
        let palette = Rc::new(RefCell::new(ColourPalette::default()));
        let mut screen = Screen::default();
        screen.init(fixture.screen_resources(), 20, 5, 0);
        let parser = fixture.with_paneless_input(|input| {
            InputParserHandle::new(
                input,
                InputOwner::Screen {
                    palette: Some(Rc::clone(&palette)),
                },
            )
        });
        fixture
            .emulator()
            .with_input_parser(parser.owner(), |parser| {
                fixture.with_paneless_input(|input| {
                    pane::input_parse_screen(input, parser, &mut screen, None, WriterTarget::Detached, bytes);
                });
            })
            .unwrap();
        assert_eq!(
            palette
                .borrow()
                .get(Colour::Palette(1)),
            Some(Colour::Rgb(0xff, 0, 0)),
            "paneless palette did not receive OSC 4"
        );
        fixture.with_paneless_input(|input| parser.release(input));
        assert_eq!(parser_count(fixture.emulator()), 1);
        screen.free();
    }

    /// Registration can run under the pane-screen borrow; release happens after that borrow ends.
    #[test]
    fn init_inside_registry_borrow() {
        let fixture = EmulatorFixture::new();
        let pane = fixture.register_pane();
        let parser = fixture.with_paneless_input(|input| InputParserHandle::new(input, InputOwner::Pane(pane)));
        fixture
            .screens()
            .with_pane_mut(pane, |screens| {
                assert!(
                    screens
                        .install_input_parser(parser)
                        .is_none()
                );
            })
            .unwrap();
        let parser = fixture
            .screens()
            .with_pane_mut(pane, |screens| screens.take_input_parser())
            .unwrap();
        let old_owner = parser
            .as_ref()
            .unwrap()
            .owner();
        fixture.with_paneless_input(|input| {
            parser
                .unwrap()
                .release(input)
        });
        assert_eq!(parser_count(fixture.emulator()), 0);
        assert_eq!(
            fixture
                .emulator()
                .with_input_parser(old_owner, |_| ()),
            None,
            "old parser registration leaked"
        );

        let previous = fixture.with_paneless_input(|input| {
            fixture
                .screens()
                .with_pane_mut(pane, |screens| {
                    screens.install_input_parser(InputParserHandle::new(input, InputOwner::Pane(pane)))
                })
                .unwrap()
        });
        assert!(previous.is_none());
        let parser = fixture
            .screens()
            .with_pane_mut(pane, |screens| screens.take_input_parser())
            .unwrap();
        let owner = parser
            .as_ref()
            .unwrap()
            .owner();
        assert_eq!(
            fixture
                .emulator()
                .with_input_parser(owner, |_| ()),
            Some(()),
            "parser was not registered"
        );
        fixture.with_paneless_input(|input| {
            parser
                .unwrap()
                .release(input)
        });
        assert_eq!(parser_count(fixture.emulator()), 0);
        assert_eq!(
            fixture
                .emulator()
                .with_input_parser(owner, |_| ()),
            None,
            "parser registration leaked"
        );
    }

    /// Palette changes request redraw without emitting bytes when no client is attached.
    struct NoClientOutput;

    impl ScreenOutput for NoClientOutput {
        fn install_pane_target(&self, context: &mut DrawingContext, pane: PaneKey) {
            context.set_target(DrawingTarget::Pane {
                pane,
            });
        }

        fn pane_needs_sync(&self, _: PaneKey) -> bool {
            false
        }

        fn send(
            &self,
            _: &mut WriterDispatchState,
            _: &mut WriterScreen<'_>,
            command: ScreenOutputCommand<'_>,
            _: &mut DrawingContext,
        ) {
            assert!(matches!(command, ScreenOutputCommand::SyncStart));
        }

        fn redraw_line(
            &self,
            _: &mut WriterDispatchState,
            _: &mut WriterScreen<'_>,
            _: &mut DrawingContext,
            _: u32,
        ) {
            unreachable!("palette changes request a whole-pane redraw")
        }

        fn redraw_pane(&self, _: &mut WriterDispatchState, _: &mut WriterScreen<'_>, _: &mut DrawingContext) {
            unreachable!("palette changes use the installed redraw route")
        }

        fn dispatch_or_redraw(
            &self,
            _: &mut WriterDispatchState,
            _: &mut WriterScreen<'_>,
            _: &mut DrawingContext,
            _: ScreenOutputCommand<'_>,
            _: Redraw,
        ) {
            unreachable!("palette changes do not emit incremental output")
        }

        fn redraw(&self, _: &DrawingContext, row: u32, count: u32) {
            assert_eq!((row, count), (0, 5), "palette changes redraw the full pane");
        }

        fn pane_is_obscured(&self, _: PaneKey) -> bool {
            false
        }

        fn uncovered_ranges(
            &self,
            _: PaneKey,
            _: &mut WriterScreen<'_>,
            _: i32,
            _: i32,
            _: u32,
        ) -> DrawingRanges {
            unreachable!("palette changes do not emit incremental output")
        }

        fn pane_offset(&self, _: PaneKey) -> Point<i32> {
            Point::default()
        }

        fn cursor_moved(&self, _: PaneKey) {
            unreachable!("palette changes do not move the cursor")
        }

        fn send_sync_scroll(
            &self,
            _: &mut WriterDispatchState,
            _: &mut WriterScreen<'_>,
            _: &mut DrawingContext,
            _: u32,
        ) {
            unreachable!("palette changes do not scroll")
        }
    }
}
