use super::*;
use crate::platform::bytes::{build_c_string_or_fatal, c_string_bytes};
use crate::platform::posix_regex::PosixRegex;

/// Returns the first matching visible line, one-based, or zero when no line matches.
pub(crate) fn window_pane_search(pane: &Pane, term: &[u8], regex: bool, ignore_case: bool) -> u32 {
    let grid = pane
        .base()
        .grid();
    let term = c_string_bytes(term);
    let mut glob_pattern = Vec::new();
    let expression = if regex {
        let pattern = build_c_string_or_fatal(|message| message.bytes(term));
        let flags = REG_EXTENDED | if ignore_case { REG_ICASE } else { 0 };
        let Some(expression) = PosixRegex::new(&pattern, flags) else {
            return 0;
        };
        Some(expression)
    } else {
        glob_pattern.reserve(term.len() + 2);
        glob_pattern.push(b'*');
        glob_pattern.extend_from_slice(term);
        glob_pattern.push(b'*');
        None
    };
    for row in 0..grid.height {
        let mut line = grid.view_string_cells(0, row, grid.width);
        while line
            .last()
            .is_some_and(|byte| matches!(*byte, b' ' | b'\t'..=b'\r'))
        {
            line.pop();
        }
        crate::log_debug!("window_pane_search: {}", LogBytes::new(&line));
        let found = if let Some(expression) = &expression {
            line.push(0);
            let text = CStr::from_bytes_until_nul(&line).expect("line has an appended terminator");
            expression.exec_at(text, 0, &mut [], 0)
        } else {
            fnmatch::matches(&glob_pattern, &line, ignore_case)
        };
        if found {
            return row + 1;
        }
    }
    0
}
