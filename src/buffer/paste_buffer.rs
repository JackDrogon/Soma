use std::cmp::Ordering;
use std::ffi::CString;

use bstr::{BStr, BString};

use crate::kernel::sort::{SortCriteria, SortOrder};
use crate::platform::text_diagnostics::WidthTableExt;
use crate::text::vis::VisFlags;
use crate::text::width::WidthTable;

/// An owned paste buffer snapshot.
/// Mirrors `struct paste_buffer`: data remains arbitrary bytes, while the name,
/// creation timestamp and insertion serial travel with each clone. Stored buffers
/// have nonempty data; snapshots never borrow the store across notifications.
#[derive(Clone)]
pub struct PasteBuffer {
    data: Vec<u8>,
    name: BString,
    created: i64,
    automatic: bool,
    order: u32,
}

impl PasteBuffer {
    /// Creates an owned snapshot from the store's payload and assigned metadata.
    pub(crate) fn new(data: Vec<u8>, name: BString, created: i64, automatic: bool, order: u32) -> Self {
        Self {
            data,
            name,
            created,
            automatic,
            order,
        }
    }

    /// Borrows the complete binary payload, including any embedded NUL bytes.
    pub fn data(&self) -> &[u8] {
        &self.data
    }

    /// Replaces the payload while preserving the snapshot's metadata.
    pub(crate) fn set_data(&mut self, data: Vec<u8>) {
        self.data = data;
    }

    /// Borrows the stored raw-byte name for the lifetime of this snapshot.
    pub fn name(&self) -> &BStr {
        self.name
            .as_ref()
    }

    /// Replaces the raw name after the store has updated its indexes.
    pub(crate) fn set_name(&mut self, name: BString) {
        self.name = name;
    }

    /// Reports whether the store assigned this buffer's name automatically.
    pub(crate) fn automatic(&self) -> bool {
        self.automatic
    }

    /// Changes automatic-name membership without updating the store's counters.
    pub(crate) fn set_automatic(&mut self, automatic: bool) {
        self.automatic = automatic;
    }

    /// Creation time in Unix seconds, retained when the snapshot is cloned.
    pub fn created(&self) -> i64 {
        self.created
    }

    /// Store-assigned insertion serial used for newest-first ordering, not a timestamp.
    pub fn order(&self) -> u32 {
        self.order
    }

    /// Payload length in bytes, before preview escaping or terminal-width measurement.
    pub fn size(&self) -> usize {
        self.data
            .len()
    }

    /// A short printable preview of a paste buffer, the value behind
    /// `#{buffer_sample}`.
    ///
    /// The sample is the buffer's leading bytes escaped by [`WidthTableExt::strvis`], cut at
    /// [`SAMPLE_WIDTH`] escaped bytes and marked with [`SAMPLE_ELLIPSIS`] when
    /// anything was left out. The cut is a byte position, not a character boundary:
    /// C overwrote the escaped bytes there and that position is kept exactly,
    /// including in the middle of a multi-byte character.
    ///
    /// The add, set and replace paths all refuse a
    /// zero-length buffer, so an empty sample is unreachable in the server. A zero
    /// length is still the old `xreallocarray` error: the process ends under
    /// `fatalx` before any allocation, rather than returning an empty string.
    ///
    /// The returned string is the caller's; nothing is handed back to C to free.
    /// Port of `paste_make_sample()`.
    pub fn sample(&self, utf8: &WidthTable) -> CString {
        let flags = VisFlags::OCTAL | VisFlags::CSTYLE | VisFlags::TAB | VisFlags::NL;
        let size = self
            .data
            .len();
        let len = size.min(SAMPLE_WIDTH);

        // C's `xreallocarray(NULL, len, 8)` ends the process on a zero count before
        // allocating. Production never stores an empty buffer; the old error stays.
        if len == 0 {
            crate::fatalx!("xreallocarray: zero size");
        }

        // Eight bytes per source byte, as C reserved, also leaves room for the truncation mark.
        let mut sample = Vec::with_capacity(len * 8);
        let escaped = utf8.strvis(&self.data[..len], flags);
        sample.extend_from_slice(&escaped);

        // Either the buffer had more bytes than the width, or escaping grew them
        // past it. Escaping never shrinks, so a sample wide enough to cut has
        // already reserved the room the mark needs.
        if size > SAMPLE_WIDTH || sample.len() > SAMPLE_WIDTH {
            sample.truncate(SAMPLE_WIDTH);
            sample.extend_from_slice(SAMPLE_ELLIPSIS);
        }

        // `VIS_OCTAL` and `VIS_CSTYLE` escape a NUL source byte, and a multi-byte
        // character never holds one, so the escaped sample carries none.
        CString::new(sample).expect("an escaped sample has no interior NUL")
    }
}

/// Compares paste snapshots by newest insertion serial or ascending size, then raw name bytes.
/// Port of `sort_buffer_cmp()`; reversal applies to the complete comparison,
/// including name ties. The callback only reads snapshots and does not mutate the store.
pub fn buffer_order(left: &PasteBuffer, right: &PasteBuffer, criteria: &SortCriteria) -> Ordering {
    let order = match criteria.order() {
        SortOrder::SORT_CREATION => right
            .order()
            .cmp(&left.order()),
        SortOrder::SORT_SIZE => left
            .size()
            .cmp(&right.size()),
        _ => Ordering::Equal,
    };
    let order = order.then_with(|| {
        left.name()
            .cmp(right.name())
    });
    if criteria.reversed() != 0 {
        order.reverse()
    } else {
        order
    }
}

/// Escaped bytes a sample shows before it is cut short.
const SAMPLE_WIDTH: usize = 200;

/// What a cut sample ends with, in place of the escaped bytes at the cut.
const SAMPLE_ELLIPSIS: &[u8] = b"...";

#[cfg(test)]
mod tests {
    use super::{PasteBuffer, SortCriteria, SortOrder, buffer_order};
    use bstr::BString;
    use std::cmp::Ordering;

    mod sample {
        //! [`super::super::PasteBuffer::sample`] against the C body it replaced.
        //!
        //! Most cases build the sample twice from the same bytes: once with the
        //! function, once with a reference that still allocates the C way and calls the
        //! same `utf8_strvis` and `strlcpy`. The two have to agree byte for byte,
        //! including where a long or heavily escaped sample is cut, so the change of
        //! owner cannot quietly change the escaped text or the cut position.

        use crate::app::test_support::{assert_timestamped_fatal, child_log, new_run_root, run_child};
        use crate::platform::log::{log_add_level, log_open};

        use super::super::{BString, PasteBuffer, VisFlags, WidthTable, WidthTableExt};

        /// A standalone paste buffer; no buffer has to be registered with the server.
        fn buffer_over(data: &[u8]) -> PasteBuffer {
            PasteBuffer {
                data: data.to_vec(),
                name: BString::default(),
                created: 0,
                automatic: false,
                order: 0,
            }
        }

        /// Models C's escaping and byte-width cut independently of production's allocation path.
        fn reference_sample(buffer: &PasteBuffer) -> Vec<u8> {
            let width = 200;
            let len = buffer
                .data
                .len()
                .min(width);
            let utf8 = WidthTable::default();
            let mut escaped = utf8
                .strvis(&buffer.data[..len], VisFlags::OCTAL | VisFlags::CSTYLE | VisFlags::TAB | VisFlags::NL);
            if buffer
                .data
                .len()
                > width
                || escaped.len() > width
            {
                escaped.truncate(width);
                escaped.extend_from_slice(b"...");
            }
            escaped
        }

        fn sample_of(data: &[u8]) -> Vec<u8> {
            buffer_over(data)
                .sample(&WidthTable::default())
                .into_bytes()
        }

        fn assert_matches_reference(case: &str, data: &[u8]) {
            let buffer = buffer_over(data);
            let reference = reference_sample(&buffer);
            assert_eq!(sample_of(data), reference, "{case}: the sample no longer matches the C reference",);
        }

        /// Bytes whose escape crosses the width: the 200th source byte opens a
        /// multi-byte character that `utf8_strvis` cannot complete, so it is escaped
        /// octally and the cut lands inside that escape.
        fn utf8_across_the_cut() -> Vec<u8> {
            let mut data = vec![b'a'; 199];
            data.extend_from_slice("ééé".as_bytes());
            data
        }

        #[test]
        fn escaped_samples_match_the_c_reference() {
            for (case, data) in [
                ("one byte", vec![b'a']),
                ("nul, control and high bytes", vec![0, 1, 0x7f, 0x80, 0xff]),
                ("tab, newline and escape", b"a\tb\nc\r\x1bd".to_vec()),
                ("just below the width", vec![b'a'; 199]),
                ("exactly the width", vec![b'a'; 200]),
                ("one past the width", vec![b'a'; 201]),
                ("escapes grown past the width", vec![0xff; 60]),
                (
                    "whole multi-byte characters",
                    "→→→→→"
                        .as_bytes()
                        .to_vec(),
                ),
                ("multi-byte character across the cut", utf8_across_the_cut()),
            ] {
                assert_matches_reference(case, &data);
            }
        }

        #[test]
        fn a_sample_at_or_below_the_width_is_not_marked() {
            assert_eq!(sample_of(&vec![b'a'; 199]), vec![b'a'; 199]);
            assert_eq!(sample_of(&vec![b'a'; 200]), vec![b'a'; 200]);
        }

        #[test]
        fn a_longer_buffer_is_cut_at_the_width_and_marked() {
            let mut expected = vec![b'a'; 200];
            expected.extend_from_slice(b"...");
            assert_eq!(sample_of(&vec![b'a'; 201]), expected);
        }

        /// Escaping alone can pass the width even when the buffer does not: sixty high
        /// bytes become four octal digits each.
        #[test]
        fn an_escape_past_the_width_is_cut_at_the_same_place() {
            let sample = sample_of(&[0xff; 60]);
            let mut expected = b"\\377".repeat(50);
            expected.truncate(200);
            expected.extend_from_slice(b"...");
            assert_eq!(sample, expected);
        }

        /// The cut is a byte position, so it may fall inside an escape.
        #[test]
        fn the_cut_ignores_character_boundaries() {
            let sample = sample_of(&utf8_across_the_cut());
            let mut expected = vec![b'a'; 199];
            expected.extend_from_slice(b"\\...");
            assert_eq!(sample, expected);
        }

        /// `paste_add`, `paste_set` and the one `paste_replace` call site all refuse a
        /// zero-length buffer, so an empty sample is unreachable in the server. Asking
        /// anyway is still the old `xreallocarray` error, not a one-byte overrun and
        /// not an empty sample: a zero count ends the process under `fatalx` before
        /// any allocation.
        #[test]
        fn a_zero_length_buffer_exits_like_fatalx() {
            let run_root = new_run_root("paste-sample-zero-size");

            let output = run_child(&run_root, ZERO_ENV, ZERO_TEST);
            let log = child_log(&run_root, ZERO_LOG_PREFIX);

            assert_eq!(
                output
                    .status
                    .code(),
                Some(1),
                "a zero-length sample did not exit like fatalx: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            assert_timestamped_fatal(&log, "fatal: xreallocarray: zero size");
            assert!(
                !run_root
                    .join(PROCEEDED)
                    .exists(),
                "the child finished a sample of a zero-length buffer",
            );

            std::fs::remove_dir_all(&run_root).expect("failed to clean the paste sample zero-size directory");
        }

        const PROCEEDED: &str = "proceeded";

        const ZERO_ENV: &str = "SOMA_PASTE_SAMPLE_ZERO_SIZE_CHILD";
        const ZERO_TEST: &str = "buffer::paste_buffer::tests::sample::zero_length_child";
        const ZERO_LOG_PREFIX: &str = "tmux-paste-sample-zero-";

        #[test]
        fn zero_length_child() {
            if std::env::var_os(ZERO_ENV).is_none() {
                return;
            }
            log_add_level();
            log_open(b"paste-sample-zero");

            let buffer = buffer_over(b"");
            let sample = buffer.sample(&WidthTable::default());

            std::fs::write(PROCEEDED, sample.as_bytes()).expect("failed to record paste sample progress");
        }
    }

    #[test]
    fn creation_size_and_byte_name_ties_preserve_reverse_policy() {
        let first = PasteBuffer {
            data: vec![1],
            name: BString::from("a"),
            created: 0,
            automatic: false,
            order: 1,
        };
        let last = PasteBuffer {
            data: vec![2],
            name: BString::from(b"\xff".as_slice()),
            created: 0,
            automatic: false,
            order: 2,
        };
        for (order, expected) in [
            (SortOrder::SORT_CREATION, Ordering::Greater),
            (SortOrder::SORT_SIZE, Ordering::Less),
            (SortOrder::SORT_NAME, Ordering::Less),
        ] {
            let mut criteria = SortCriteria::new(order, 0, &[]);
            assert_eq!(buffer_order(&first, &last, &criteria), expected);
            criteria.set_reversed(1);
            assert_eq!(buffer_order(&first, &last, &criteria), expected.reverse());
        }
    }
}
