use soma_kernel::cell::Cell;
use soma_kernel::colour::colour::Colour;

/// A text run or clear covering columns `x..x + used` on one collected line.
/// Mirrors `struct screen_write_citem`; text uses the line's byte storage and a shared cell style.
/// A wrapped continuation belongs to the run's first column, not a suffix created by trimming.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CollectItem {
    pub x: u32,
    pub used: u32,
    pub wrapped: bool,
    pub kind: CollectKind,
    pub cell: Cell,
}

/// The deferred operation for a collected span: styled ASCII bytes or a background-preserving clear.
/// Mirrors the `TEXT`/`CLEAR` discriminator and clear background in `struct screen_write_citem`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum CollectKind {
    #[default]
    Text,
    Clear {
        background: Colour,
    },
}
