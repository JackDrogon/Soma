use crate::deadline::ModeInstance;
use crate::emulator::drawing_context::DrawingContext;
use crate::kernel::model_key::PaneKey;

/// Initializes drawing state for a writer that draws somewhere other than a pane.
pub(crate) type InitDrawingContext = fn(WriterTarget, &mut DrawingContext);

/// The exact screen owner used when a non-pane writer prepares terminal output.
#[derive(Clone, Debug, Default)]
pub enum WriterTarget {
    #[default]
    Detached,
    PaneBase,
    Mode(PaneKey, ModeInstance),
}
