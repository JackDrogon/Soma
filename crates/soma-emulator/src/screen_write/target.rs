use soma_deadline::deadline_owner::ModeInstance;
use soma_kernel::model_key::PaneKey;

use crate::drawing_context::DrawingContext;

/// Initializes drawing state for a writer that draws somewhere other than a pane.
pub(crate) type InitDrawingContext = fn(WriterTarget, &mut DrawingContext);

/// The exact screen owner used when a non-pane writer prepares terminal output.
#[derive(Clone, Debug, Default)]
pub enum WriterTarget {
    /// A caller-owned screen with no pane routing unless an initializer installs it.
    #[default]
    Detached,
    /// The pane's normal application screen rather than an active mode screen.
    PaneBase,
    /// A specific pane mode instance, retained even if another mode becomes current.
    Mode(PaneKey, ModeInstance),
}
