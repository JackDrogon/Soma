//! A cell on the screen: where it is, what it holds and how it is drawn (positions and extents, cell content and
//! attributes, hyperlink identities, styles and border line styles).

pub mod attributes;
/// Defines configured pane, menu and popup border line styles.
pub mod border;
/// Describes unpacked screen cells, storage flags and default drawing values.
pub mod cell;
pub mod geometry;
/// Gives screen hyperlinks nonzero registry-local identities.
pub mod link;
/// Parses drawing styles and models alignment, mouse ranges and colour defaults.
pub mod style;
/// Caches rendered status-line bytes with their mouse-sensitive spans.
pub mod style_line;

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test fixture: a failed setup step fails the test that called it")]
mod test_fixtures;
