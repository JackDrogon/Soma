use super::*;

pub unsafe fn window_pane_search(
    pane_pointer: *mut Pane,
    term: *const c_char,
    regex: i32,
    ignore_case: i32,
) -> u32 {
    let screen = &(*pane_pointer).base;
    let grid = screen.grid();
    let mut regex_state = regex_t {
        buffer: ptr::null_mut(),
        allocated: 0,
        used: 0,
        syntax: 0,
        fastmap: ptr::null_mut(),
        translate: ptr::null_mut(),
        re_nsub: 0,
        can_be_null_regs_allocated_fastmap_accurate_no_sub_not_bol_not_eol_newline_anchor: [0; 1],
        c2rust_padding: [0; 7],
    };
    let mut flags = 0;
    let glob_pattern = if regex == 0 {
        let term_bytes = c_string_slice!(term);
        let mut pattern = Vec::with_capacity(term_bytes.len() + 2);
        pattern.push(b'*');
        pattern.extend_from_slice(term_bytes);
        pattern.push(b'*');
        Some(pattern)
    } else {
        if ignore_case != 0 {
            flags |= REG_ICASE;
        }
        if regcomp(&raw mut regex_state, term, flags | REG_EXTENDED) != 0 {
            return 0;
        }
        None
    };
    let mut i = 0;
    while i < grid.height {
        let mut line = (screen.grid()).view_string_cells(0, i, grid.width);
        while line
            .last()
            .is_some_and(|byte| matches!(*byte, b' ' | b'\t'..=b'\r'))
        {
            line.pop();
        }
        crate::log_debug!("window_pane_search: {}", LogBytes::new(&line));
        let found = if regex == 0 {
            fnmatch::matches(
                glob_pattern
                    .as_deref()
                    .expect("glob search builds a pattern"),
                &line,
                ignore_case != 0,
            )
        } else {
            line.push(0);
            regexec(
                &raw mut regex_state,
                line.as_ptr()
                    .cast(),
                0,
                ptr::null_mut(),
                0,
            ) == 0
        };
        if found {
            break;
        }
        i += 1;
    }
    if regex != 0 {
        regfree(&raw mut regex_state);
    }
    if i == grid.height {
        return 0;
    }
    i + 1
}
