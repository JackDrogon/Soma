use crate::app::log::log_debug;
use crate::app::tmux::{find_home_bytes, global_options};
use crate::platform::bytes::build_c_string_or_fatal;
pub use crate::platform::libc_bindings::FILE;
use crate::platform::libc_bindings::{fclose, fopen, fputc, fputs, free, getline, strerror, strsep};
pub use crate::ui::prompt::prompt_type;
use crate::ui::prompt::{prompt_type_0 as prompt_type_from_string, prompt_type_string};
use nix::errno::Errno;
use std::ffi::{CStr, CString};
use std::ptr;

pub const PROMPT_NTYPES: u32 = 2;
// The server root will own this when global state is moved out of modules.
static mut PROMPT_HISTORY: [Vec<CString>; 2] = [const { Vec::new() }; 2];

fn add_history(entries: &mut Vec<CString>, line: &CStr, limit: usize) {
    let adding = entries
        .last()
        .is_none_or(|last| last.as_c_str() != line);
    if limit > entries.len() && !adding {
        return;
    }
    let new_size = if limit > entries.len() {
        entries.len() + 1
    } else {
        limit
    };
    let removed = (entries.len() + usize::from(adding) - new_size).min(entries.len());
    if removed == 0 && new_size <= entries.len() {
        return;
    }
    entries.drain(..removed);
    if adding && new_size > 0 {
        entries.push(line.to_owned());
    }
}

unsafe fn prompt_find_history_file() -> Option<CString> {
    // SAFETY: the global option store lives for the server role.
    let options = &mut *global_options;
    let history_file = options.string(b"history-file");
    if history_file.is_empty() {
        return None;
    }
    if history_file.starts_with(b"/") {
        return Some(build_c_string_or_fatal(|path| path.bytes(&history_file)));
    }
    if !history_file.starts_with(b"~/") {
        return None;
    }
    let home = find_home_bytes()?;
    Some(build_c_string_or_fatal(|path| {
        path.bytes(&home);
        path.bytes(&history_file[1..]);
    }))
}
unsafe fn prompt_add_typed_history(mut line: *mut ::core::ffi::c_char) {
    let mut typestr: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut r#type: prompt_type = prompt_type::PROMPT_TYPE_INVALID;
    typestr = strsep(&raw mut line, b":\0".as_ptr() as *const ::core::ffi::c_char);
    if !line.is_null() {
        r#type = prompt_type_from_string(typestr);
    }
    if r#type.0 == prompt_type::PROMPT_TYPE_INVALID.0 {
        if !line.is_null() {
            line = line.offset(-1);
            *line = b':' as ::core::ffi::c_char;
        }
        prompt_add_history(typestr, prompt_type::PROMPT_TYPE_COMMAND.0);
    } else {
        prompt_add_history(line, r#type.0);
    };
}
pub unsafe fn prompt_load_history() {
    let mut f: *mut FILE = ptr::null_mut();
    let mut line: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut length: usize = 0;
    let Some(history_file) = prompt_find_history_file() else {
        return;
    };
    log_debug(b"loading history from %s\0".as_ptr() as *const ::core::ffi::c_char, history_file.as_ptr());
    f = fopen(history_file.as_ptr(), b"r\0".as_ptr() as *const ::core::ffi::c_char);
    if f.is_null() {
        log_debug(
            b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char,
            history_file.as_ptr(),
            strerror(Errno::last_raw()),
        );
        return;
    }
    loop {
        let got = getline(&raw mut line, &raw mut length, f) as isize;
        if got == -1 {
            break;
        }
        if got > 0 && i32::from(*line.offset(got - 1)) == i32::from(b'\n') {
            *line.offset(got - 1) = b'\0' as ::core::ffi::c_char;
        }
        if got > 0 {
            prompt_add_typed_history(line);
        }
    }
    free(line as *mut ::core::ffi::c_void);
    fclose(f);
}
pub unsafe fn prompt_save_history() {
    let mut f: *mut FILE = ptr::null_mut();
    let Some(history_file) = prompt_find_history_file() else {
        return;
    };
    log_debug(b"saving history to %s\0".as_ptr() as *const ::core::ffi::c_char, history_file.as_ptr());
    f = fopen(history_file.as_ptr(), b"w\0".as_ptr() as *const ::core::ffi::c_char);
    if f.is_null() {
        log_debug(
            b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char,
            history_file.as_ptr(),
            strerror(Errno::last_raw()),
        );
        return;
    }
    for history_type in 0..PROMPT_NTYPES {
        for entry in &*(&raw const PROMPT_HISTORY[history_type as usize]) {
            fputs(prompt_type_string(prompt_type(history_type)), f);
            fputc(i32::from(b':'), f);
            fputs(entry.as_ptr(), f);
            fputc(i32::from(b'\n'), f);
        }
    }
    fclose(f);
}
pub unsafe fn prompt_up_history(mut idx: *mut u32, mut r#type: u32) -> *const ::core::ffi::c_char {
    if r#type >= PROMPT_NTYPES {
        return ptr::null();
    }
    let entries = &*(&raw const PROMPT_HISTORY[r#type as usize]);
    let size = entries.len() as u32;
    if size == 0 || *idx.offset(r#type as isize) == size {
        return ptr::null();
    }
    *idx.offset(r#type as isize) += 1;
    entries[(size - *idx.offset(r#type as isize)) as usize].as_ptr()
}
pub unsafe fn prompt_down_history(mut idx: *mut u32, mut r#type: u32) -> *const ::core::ffi::c_char {
    if r#type >= PROMPT_NTYPES {
        return b"\0".as_ptr() as *const ::core::ffi::c_char;
    }
    let entries = &*(&raw const PROMPT_HISTORY[r#type as usize]);
    let size = entries.len() as u32;
    if size == 0 || *idx.offset(r#type as isize) == 0 {
        return b"\0".as_ptr() as *const ::core::ffi::c_char;
    }
    *idx.offset(r#type as isize) -= 1;
    if *idx.offset(r#type as isize) == 0 {
        return b"\0".as_ptr() as *const ::core::ffi::c_char;
    }
    entries[(size - *idx.offset(r#type as isize)) as usize].as_ptr()
}
pub unsafe fn prompt_add_history(mut line: *const ::core::ffi::c_char, mut r#type: u32) {
    if r#type >= PROMPT_NTYPES {
        return;
    }
    // SAFETY: the global option store lives for the server role.
    let options = &mut *global_options;
    let limit = options.number(b"prompt-history-limit") as usize;
    add_history(&mut *(&raw mut PROMPT_HISTORY[r#type as usize]), CStr::from_ptr(line), limit);
}
pub unsafe fn prompt_history_size(mut r#type: prompt_type) -> u32 {
    if r#type.0 >= PROMPT_NTYPES {
        return 0;
    }
    (*(&raw const PROMPT_HISTORY[r#type.0 as usize])).len() as u32
}
pub unsafe fn prompt_history_get(mut r#type: prompt_type, mut idx: u32) -> *const ::core::ffi::c_char {
    if r#type.0 >= PROMPT_NTYPES {
        return ptr::null();
    }
    let entries = &*(&raw const PROMPT_HISTORY[r#type.0 as usize]);
    match entries.get(idx as usize) {
        Some(entry) => entry.as_ptr(),
        None => ptr::null(),
    }
}
pub unsafe fn prompt_history_clear(mut r#type: prompt_type) {
    if r#type.0 >= PROMPT_NTYPES {
        return;
    }
    (*(&raw mut PROMPT_HISTORY[r#type.0 as usize])).clear();
}

#[cfg(test)]
mod tests {
    use super::add_history;

    #[test]
    fn history_preserves_order_and_deduplicates_only_last_entry() {
        let mut entries = Vec::new();
        add_history(&mut entries, c"first", 2);
        add_history(&mut entries, c"second", 2);
        add_history(&mut entries, c"second", 2);
        assert_eq!(entries, [c"first".to_owned(), c"second".to_owned()]);
        add_history(&mut entries, c"first", 2);
        assert_eq!(entries, [c"second".to_owned(), c"first".to_owned()]);
        add_history(&mut entries, c"unused", 0);
        assert!(entries.is_empty());
    }
}
