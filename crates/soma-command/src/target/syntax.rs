//! Byte target syntax, aliases and numeric components from tmux `cmd-find.c`.
//! Parsing owns non-empty parts but does not consult or change registry state.

use soma_text::strtonum;

/// The directory a client target may leave off its tty (`_PATH_DEV`).
const DEV_DIRECTORY: &[u8] = b"/dev/";

/// The count after a leading `+` or `-` in a relative target: 1 when there
/// is none, `None` when it is not a number from 1 to `INT_MAX`.
/// Preserves the numeric rules of `cmd_find_get_window_with_session()` and
/// `cmd_find_get_pane_with_window()`.
pub(super) fn relative_count(digits: &[u8]) -> Option<i32> {
    if digits.is_empty() {
        return Some(1);
    }
    let count = strtonum::strtonum(digits, 1, i32::MAX.into()).ok()?;
    // Bounded by `INT_MAX` just above.
    Some(count as i32)
}

/// An index from 0 to `INT_MAX`, or `None` when `name` is not one.
/// Preserves the index parsing in `cmd_find_get_window_with_session()` and
/// `cmd_find_get_pane_with_window()` without resolving an object.
pub(super) fn target_index(name: &[u8]) -> Option<i32> {
    let index = strtonum::strtonum(name, 0, i32::MAX.into()).ok()?;
    // Bounded by `INT_MAX` just above.
    Some(index as i32)
}

/// Borrows a client target after removing at most one trailing `:`, as
/// `cmd_find_client()` does. No other bytes are normalized.
pub(super) fn client_target_name(target: &[u8]) -> &[u8] {
    target
        .strip_suffix(b":")
        .unwrap_or(target)
}

/// Matches the name/tty alternatives of `cmd_find_client()`. An empty tty
/// cannot match; a non-empty tty also accepts its spelling without `/dev/`.
pub(super) fn client_target_matches(target: &[u8], name: &[u8], ttyname: &[u8]) -> bool {
    if target == name {
        return true;
    }
    if ttyname.is_empty() {
        return false;
    }
    target == ttyname || ttyname.strip_prefix(DEV_DIRECTORY) == Some(target)
}

#[cfg(test)]
mod tests {
    use super::{client_target_matches, client_target_name, relative_count, target_index};

    /// Cases from the differential run against the C comparisons (18,600
    /// client targets and 1,600 name pairs).
    #[test]
    fn client_targets_match_name_tty_or_tty_under_dev() {
        let matches = |target: &[u8], name: &[u8], ttyname: &[u8]| {
            client_target_matches(client_target_name(target), name, ttyname)
        };
        assert!(matches(b"client-42", b"client-42", b""));
        assert!(matches(b"/dev/pts/1", b"client-42", b"/dev/pts/1"));
        assert!(matches(b"pts/1", b"client-42", b"/dev/pts/1"));
        // One trailing `:` is dropped, not two.
        assert!(matches(b"pts/1:", b"client-42", b"/dev/pts/1"));
        assert!(!matches(b"pts/1::", b"client-42", b"/dev/pts/1"));
        // An empty tty matches nothing, not even an empty target.
        assert!(!matches(b"", b"client-42", b""));
        assert!(matches(b"", b"client-42", b"/dev/"));
        assert!(!matches(b"pts/1", b"client-42", b"pts/2"));
        assert!(!matches(b"\xff", b"client-42", b"/dev/\xfe"));
        assert!(matches(b"\xff", b"client-42", b"/dev/\xff"));
    }

    #[test]
    fn relative_counts_and_indexes_stay_within_int() {
        assert_eq!(relative_count(b""), Some(1));
        assert_eq!(relative_count(b"3"), Some(3));
        assert_eq!(relative_count(b"0"), None);
        assert_eq!(relative_count(b"2147483647"), Some(i32::MAX));
        assert_eq!(relative_count(b"2147483648"), None);
        assert_eq!(relative_count(b"99999999999999999999"), None);
        assert_eq!(relative_count(b"x"), None);
        assert_eq!(target_index(b"0"), Some(0));
        assert_eq!(target_index(b"2147483647"), Some(i32::MAX));
        assert_eq!(target_index(b"2147483648"), None);
        assert_eq!(target_index(b"-1"), None);
        assert_eq!(target_index(b"1x"), None);
    }
}
