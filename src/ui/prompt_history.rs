use crate::app::core::CoreHandle;
use crate::app::log::LogBytes;
use crate::app::tmux::find_home_for_core;
use crate::platform::bytes::build_c_string_or_fatal;
pub use crate::platform::libc_bindings::FILE;
use crate::platform::libc_bindings::{fclose, fopen, fputc, fputs, free, getline, strerror, strsep};
pub use crate::ui::prompt::PromptKind;
use crate::ui::prompt::{prompt_type_0 as prompt_type_from_string, prompt_type_string};
use bstr::BString;
use nix::errno::Errno;
use std::cell::RefCell;
use std::ffi::{CStr, CString};
use std::ptr;

pub const PROMPT_NTYPES: u32 = 2;

/// Prompt histories owned by one role root.
pub(crate) struct PromptHistory {
    entries: [RefCell<Vec<BString>>; PROMPT_NTYPES as usize],
}

impl PromptHistory {
    pub(crate) fn new() -> Self {
        Self {
            entries: std::array::from_fn(|_| RefCell::new(Vec::new())),
        }
    }

    fn add(&self, history_type: PromptKind, line: &[u8], limit: usize) {
        let Some(entries) = self
            .entries
            .get(history_type.0 as usize)
        else {
            return;
        };
        add_history(&mut entries.borrow_mut(), line, limit);
    }

    fn up(&self, indices: &mut [u32; PROMPT_NTYPES as usize], history_type: PromptKind) -> Option<BString> {
        let entries = self
            .entries
            .get(history_type.0 as usize)?
            .borrow();
        let size = entries.len() as u32;
        let index = &mut indices[history_type.0 as usize];
        if size == 0 || *index == size {
            return None;
        }
        *index += 1;
        Some(entries[(size - *index) as usize].clone())
    }

    fn down(&self, indices: &mut [u32; PROMPT_NTYPES as usize], history_type: PromptKind) -> BString {
        let Some(entries) = self
            .entries
            .get(history_type.0 as usize)
        else {
            return BString::default();
        };
        let entries = entries.borrow();
        let size = entries.len() as u32;
        let index = &mut indices[history_type.0 as usize];
        if size == 0 || *index == 0 {
            return BString::default();
        }
        *index -= 1;
        if *index == 0 {
            return BString::default();
        }
        entries[(size - *index) as usize].clone()
    }

    fn snapshot(&self, history_type: PromptKind) -> Vec<BString> {
        let Some(entries) = self
            .entries
            .get(history_type.0 as usize)
        else {
            return Vec::new();
        };
        entries
            .borrow()
            .clone()
    }

    fn clear(&self, history_type: PromptKind) {
        if let Some(entries) = self
            .entries
            .get(history_type.0 as usize)
        {
            entries
                .borrow_mut()
                .clear();
        }
    }
}

fn add_history(entries: &mut Vec<BString>, line: &[u8], limit: usize) {
    let adding = entries
        .last()
        .is_none_or(|last| last.as_slice() != line);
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
        entries.push(BString::from(line));
    }
}

unsafe fn prompt_find_history_file(core: CoreHandle) -> Option<CString> {
    let state = core.state();
    let history_file = state
        .options(crate::config::options::OptionOwner::Global)
        .string(b"history-file");
    if history_file.is_empty() {
        return None;
    }
    if history_file.starts_with(b"/") {
        return Some(build_c_string_or_fatal(|path| path.bytes(&history_file)));
    }
    if !history_file.starts_with(b"~/") {
        return None;
    }
    let home = find_home_for_core(core)?;
    Some(build_c_string_or_fatal(|path| {
        path.bytes(&home);
        path.bytes(&history_file[1..]);
    }))
}
unsafe fn prompt_add_typed_history(core: CoreHandle, mut line: *mut ::core::ffi::c_char) {
    let mut typestr: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut r#type: PromptKind = PromptKind::PROMPT_TYPE_INVALID;
    typestr = strsep(&raw mut line, b":\0".as_ptr() as *const ::core::ffi::c_char);
    if !line.is_null() {
        r#type = prompt_type_from_string(typestr);
    }
    let history_line = if r#type.0 == PromptKind::PROMPT_TYPE_INVALID.0 {
        if !line.is_null() {
            line = line.offset(-1);
            *line = b':' as ::core::ffi::c_char;
        }
        r#type = PromptKind::PROMPT_TYPE_COMMAND;
        typestr
    } else {
        line
    };
    prompt_add_history(core, history_line, r#type);
}
pub unsafe fn prompt_load_history(core: CoreHandle) {
    let mut f: *mut FILE = ptr::null_mut();
    let mut line: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut length: usize = 0;
    let Some(history_file) = prompt_find_history_file(core) else {
        return;
    };
    crate::log_debug!("loading history from {}", LogBytes(history_file.to_bytes()));
    f = fopen(history_file.as_ptr(), b"r\0".as_ptr() as *const ::core::ffi::c_char);
    if f.is_null() {
        crate::log_debug!(
            "{}: {}",
            LogBytes(history_file.to_bytes()),
            LogBytes::c_str(strerror(Errno::last_raw()))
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
            prompt_add_typed_history(core, line);
        }
    }
    free(line as *mut ::core::ffi::c_void);
    fclose(f);
}
pub unsafe fn prompt_save_history(core: CoreHandle) {
    let mut f: *mut FILE = ptr::null_mut();
    let Some(history_file) = prompt_find_history_file(core) else {
        return;
    };
    crate::log_debug!("saving history to {}", LogBytes(history_file.to_bytes()));
    f = fopen(history_file.as_ptr(), b"w\0".as_ptr() as *const ::core::ffi::c_char);
    if f.is_null() {
        crate::log_debug!(
            "{}: {}",
            LogBytes(history_file.to_bytes()),
            LogBytes::c_str(strerror(Errno::last_raw()))
        );
        return;
    }
    for history_type in 0..PROMPT_NTYPES {
        let entries = core
            .state()
            .with_prompt_history(|history| history.snapshot(PromptKind(history_type)));
        for entry in entries {
            fputs(prompt_type_string(PromptKind(history_type)), f);
            fputc(i32::from(b':'), f);
            let entry = build_c_string_or_fatal(|output| output.bytes(&entry));
            fputs(entry.as_ptr(), f);
            fputc(i32::from(b'\n'), f);
        }
    }
    fclose(f);
}
pub unsafe fn prompt_up_history(
    core: CoreHandle,
    indices: &mut [u32; PROMPT_NTYPES as usize],
    history_type: PromptKind,
) -> Option<BString> {
    core.state()
        .with_prompt_history(|history| history.up(indices, history_type))
}
pub unsafe fn prompt_down_history(
    core: CoreHandle,
    indices: &mut [u32; PROMPT_NTYPES as usize],
    history_type: PromptKind,
) -> BString {
    core.state()
        .with_prompt_history(|history| history.down(indices, history_type))
}
pub unsafe fn prompt_add_history(core: CoreHandle, line: *const ::core::ffi::c_char, history_type: PromptKind) {
    // SAFETY: the global option store lives for the server role.
    let limit = core
        .state()
        .options(crate::config::options::OptionOwner::Global)
        .number(b"prompt-history-limit") as usize;
    core.state()
        .with_prompt_history(|history| history.add(history_type, CStr::from_ptr(line).to_bytes(), limit));
}
pub unsafe fn prompt_history_entries(core: CoreHandle, history_type: PromptKind) -> Vec<BString> {
    core.state()
        .with_prompt_history(|history| history.snapshot(history_type))
}
pub unsafe fn prompt_history_clear(core: CoreHandle, history_type: PromptKind) {
    core.state()
        .with_prompt_history(|history| history.clear(history_type));
}

#[cfg(test)]
mod tests {
    use bstr::BString;

    use super::{PromptHistory, PromptKind, add_history};

    #[test]
    fn history_preserves_order_and_deduplicates_only_last_entry() {
        let mut entries = Vec::new();
        add_history(&mut entries, b"first", 2);
        add_history(&mut entries, b"second", 2);
        add_history(&mut entries, b"second", 2);
        assert_eq!(entries, [BString::from("first"), BString::from("second")]);
        add_history(&mut entries, b"first", 2);
        assert_eq!(entries, [BString::from("second"), BString::from("first")]);
        add_history(&mut entries, b"unused", 0);
        assert!(entries.is_empty());
    }

    #[test]
    fn history_navigation_returns_owned_raw_bytes() {
        let history = PromptHistory::new();
        history.add(PromptKind::PROMPT_TYPE_COMMAND, b"first-\xff", 2);
        history.add(PromptKind::PROMPT_TYPE_COMMAND, b"second", 2);
        let mut indices = [0; 2];

        assert_eq!(history.up(&mut indices, PromptKind::PROMPT_TYPE_COMMAND), Some(BString::from("second")));
        assert_eq!(
            history.up(&mut indices, PromptKind::PROMPT_TYPE_COMMAND),
            Some(BString::from(b"first-\xff"))
        );
        assert_eq!(history.up(&mut indices, PromptKind::PROMPT_TYPE_COMMAND), None);
        assert_eq!(history.down(&mut indices, PromptKind::PROMPT_TYPE_COMMAND), BString::from("second"));
        assert_eq!(history.down(&mut indices, PromptKind::PROMPT_TYPE_COMMAND), BString::default());
    }
}
