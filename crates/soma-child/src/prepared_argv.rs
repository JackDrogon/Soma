use std::ptr;

use super::exec_string::ExecString;

/// Owns the argument strings and their terminal-null argv pointer table.
/// Both this table and its strings must remain live through child exec or `_exit`.
pub struct PreparedArgv {
    pointers: Vec<*const u8>,
    _words: Vec<ExecString>,
}

/// Immutable argv table borrowed from parent-side preparations, including its terminal null.
#[derive(Clone, Copy)]
pub struct ChildArgv<'a> {
    pointers: &'a [*const u8],
}

impl<'a> ChildArgv<'a> {
    /// Borrows a frozen argv table whose strings remain live through child exec.
    pub(crate) fn new(pointers: &'a [*const u8]) -> Self {
        Self {
            pointers,
        }
    }

    /// Frozen argv pointers including the terminal null, valid while the preparation owners remain live.
    pub(crate) fn entries(self) -> &'a [*const u8] {
        self.pointers
    }
}

impl PreparedArgv {
    /// Copies each argument up to its first NUL and prepares the terminal null before fork.
    pub fn from_words(words: &[&[u8]]) -> Self {
        let words: Vec<_> = words
            .iter()
            .map(|word| ExecString::new(word))
            .collect();
        let mut pointers = Vec::with_capacity(words.len() + 1);
        pointers.extend(
            words
                .iter()
                .map(|word| word.as_ptr()),
        );
        pointers.push(ptr::null());
        Self {
            pointers,
            _words: words,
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
        use std::ptr;

        use crate::prepared_argv::PreparedArgv;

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
            let raw = b"raw-\xff".as_slice();
            let words = [b"".as_slice(), raw, b"tail"];

            // When
            let prepared = PreparedArgv::from_words(&words);
            let view = prepared.child_view();

            // Then
            let owned = &prepared._words;
            assert_eq!(view.entries(), &[owned[0].as_ptr(), owned[1].as_ptr(), owned[2].as_ptr(), ptr::null()]);
            assert_eq!(
                owned
                    .iter()
                    .map(|word| word.as_bytes())
                    .collect::<Vec<_>>(),
                words
            );
        }

        #[test]
        fn raw_arguments_own_their_strings_and_terminal_null() {
            let mut first = b"raw-\xff\0ignored".to_vec();
            let prepared = PreparedArgv::from_words(&[&first, b"second"]);
            first.fill(b'x');
            let view = prepared.child_view();

            let owned = &prepared._words;
            assert_eq!(view.entries(), &[owned[0].as_ptr(), owned[1].as_ptr(), ptr::null()]);
            assert_eq!(owned[0].as_bytes_with_nul(), b"raw-\xff\0");
            assert_eq!(owned[1].as_bytes_with_nul(), b"second\0");
        }
    }
}
