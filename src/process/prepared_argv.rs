use core::ffi::c_char;
use std::ffi::CStr;
use std::marker::PhantomData;
use std::ptr;

/// Owns the terminal-null argv pointer table while borrowing all argument strings.
/// Both this table and its strings must remain live through child exec or `_exit`.
pub struct PreparedArgv<'a> {
    pointers: Vec<*const c_char>,
    words: PhantomData<&'a CStr>,
}

/// Immutable argv table borrowed from parent-side preparations, including its terminal null.
#[derive(Clone, Copy)]
pub struct ChildArgv<'a> {
    pointers: &'a [*const c_char],
}

impl<'a> ChildArgv<'a> {
    /// Borrows a frozen argv table whose strings remain live through child exec.
    pub(crate) fn new(pointers: &'a [*const c_char]) -> Self {
        Self {
            pointers,
        }
    }

    /// Frozen argv pointers including the terminal null, valid while the preparation owners remain live.
    pub(crate) fn entries(self) -> &'a [*const c_char] {
        self.pointers
    }
}

impl<'a> PreparedArgv<'a> {
    /// Borrows every argument through child exec and prepares the terminal null before fork.
    pub fn from_words(words: &[&'a CStr]) -> Self {
        let mut pointers = Vec::with_capacity(words.len() + 1);
        pointers.extend(
            words
                .iter()
                .map(|word| word.as_ptr()),
        );
        pointers.push(ptr::null());
        Self {
            pointers,
            words: PhantomData,
        }
    }

    /// Borrows the completed argv table without allocating.
    pub fn child_view(&self) -> ChildArgv<'_> {
        ChildArgv {
            pointers: &self.pointers,
        }
    }
}

#[cfg(test)]
mod tests {
    mod given_prepared_process_inputs {
        use crate::process::PreparedArgv;
        use std::ffi::CString;
        use std::ptr;

        /// Given no words, when argv is prepared, then only the terminal null is emitted.
        #[test]
        fn empty_arguments_have_no_program_and_one_terminal_null() {
            // When
            let prepared = PreparedArgv::from_words(&[]);
            let view = prepared.child_view();

            // Then
            assert_eq!(view.entries(), &[ptr::null()]);
        }

        /// Given an empty word and raw bytes, when argv is prepared, then neither ends the argument table.
        #[test]
        fn empty_and_non_utf8_words_keep_their_positions() {
            // Given
            let raw = CString::new(b"raw-\xff".as_slice()).unwrap();
            let words = [c"", raw.as_c_str(), c"tail"];

            // When
            let prepared = PreparedArgv::from_words(&words);
            let view = prepared.child_view();

            // Then
            assert_eq!(view.entries(), &[words[0].as_ptr(), raw.as_ptr(), words[2].as_ptr(), ptr::null()]);
        }

        #[test]
        fn raw_arguments_keep_their_borrowed_strings_and_terminal_null() {
            let first = CString::new(b"raw-\xff".as_slice()).unwrap();
            let second = c"second";
            let prepared = PreparedArgv::from_words(&[first.as_c_str(), second]);
            let view = prepared.child_view();

            assert_eq!(view.entries(), &[first.as_ptr(), second.as_ptr(), ptr::null()]);
        }
    }
}
