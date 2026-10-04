#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CoordinateTarget {
    Top,
    Bottom,
    Left,
    Right,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}
