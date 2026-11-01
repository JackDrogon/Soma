use std::cell::{Cell, RefCell};
use std::collections::VecDeque;

use bstr::BString;
use jiff::Timestamp;
use soma_config::options::option_owner::OptionOwner;
use soma_kernel::error::bytes::{ByteWriter, build_bytes};
use soma_mux::options::option_views::OptionViews;
use soma_platform::log::log_bytes::LogBytes;
use soma_text::c_string::c_string_bytes;

/// One message the log kept for `show-messages`.
///
/// The text ends at the first NUL, as the C string readers did; the number and
/// timestamp are the other two fields `show-messages` exposes.
/// Mirrors upstream `struct message_entry`; each entry owns its message bytes.
#[derive(Clone)]
pub struct MessageEntry {
    /// Owned message bytes ending before the first NUL, without requiring valid UTF-8.
    pub text: BString,
    /// Insertion serial exposed by `show-messages`, wrapping after `u32::MAX`.
    pub number: u32,
    /// Wall-clock timestamp captured when the message was recorded.
    pub time: Timestamp,
}

/// Role-owned message history in insertion order with a wrapping `u_int` serial counter.
///
/// Mirrors upstream `message_log` and `message_next`; status messages and the command queue write it,
/// `show-messages` reads it, and `message-limit` retention is applied after each insertion.
pub struct MessageLog {
    entries: RefCell<VecDeque<MessageEntry>>,
    next: Cell<u32>,
}

impl MessageLog {
    /// Creates an empty log whose first message is number 0.
    pub fn new() -> Self {
        Self {
            entries: RefCell::new(VecDeque::new()),
            next: Cell::new(0),
        }
    }

    /// Builds a byte-preserving C-string message, then records it with the current time.
    /// Port of `server_add_message()`: the builder runs before any log borrow, so it may itself add
    /// messages; the global `message-limit` is read at this write point and trims the log.
    pub fn add(&self, options: OptionViews<'_>, build: impl FnOnce(&mut ByteWriter)) {
        let mut text = build_bytes(build);
        text.truncate(c_string_bytes(&text).len());
        let text = BString::from(text);
        soma_platform::log_debug!("message: {}", LogBytes::new(&text));
        let time = Timestamp::now();
        let limit = options
            .at(OptionOwner::Global)
            .number(b"message-limit") as u32;
        self.record(text, time, limit);
    }

    /// Returns the kept messages, newest first, which is the order show-messages prints.
    /// The snapshot is owned so formatting may re-enter the log while it is printed.
    pub fn newest_first(&self) -> Vec<MessageEntry> {
        self.entries
            .borrow()
            .iter()
            .rev()
            .cloned()
            .collect()
    }

    /// Commits one built message under its serial and applies the fixed C trimming rule.
    fn record(&self, text: BString, time: Timestamp, limit: u32) {
        let number = self
            .next
            .get();
        // Wraps like C: message numbers are a u_int serial, and the trim below uses that wrap.
        self.next
            .set(number.wrapping_add(1));

        let mut entries = self
            .entries
            .borrow_mut();
        entries.push_back(MessageEntry {
            text,
            number,
            time,
        });
        trim(
            &mut entries,
            self.next
                .get(),
            limit,
        );
    }
}

impl Default for MessageLog {
    fn default() -> Self {
        Self::new()
    }
}

/// Drops the messages `message-limit` no longer covers.
///
/// The rule is the fixed C tmux one, oddities included, because
/// `message_number` is user visible. Two of those oddities matter:
///
/// - a limit of zero covers nothing, so it drops the message just added as well, because the
///   counter has already moved past it;
/// - the sum wraps with the counter, so around the `u_int` wrap the log is briefly emptied even
///   though the limit did not change.
///
/// Numbers only grow along the log, so the first message still covered ends
/// the sweep. Port of the trimming loop in `server_add_message()`.
fn trim(entries: &mut VecDeque<MessageEntry>, next: u32, limit: u32) {
    while let Some(oldest) = entries.front() {
        // The C serial sum wraps, briefly emptying the log at overflow.
        if oldest
            .number
            .wrapping_add(limit)
            >= next
        {
            break;
        }
        entries.pop_front();
    }
}

#[cfg(test)]
mod tests {
    //! What the message log stores, in what order it is read back, and what `message-limit` drops.
    //!
    //! Each case builds a fresh fixture (empty log, counter at 0) with its own options.
    use crate::test_fixtures::MessageFixture;

    fn owned(text: &[u8], number: u32) -> (Vec<u8>, u32) {
        (text.to_vec(), number)
    }

    /// Starts this test's log counter at `first`. A server only reaches serials near `u32::MAX` after
    /// billions of messages, so the serial and wrap tests set the counter on their own root.
    fn count_from(log: &MessageFixture, first: u32) {
        let message_log = log
            .ui()
            .borrow()
            .message_log();
        message_log
            .next
            .set(first);
    }

    /// Given a message builder, when it re-enters the log, then both entries commit without a live borrow.
    #[test]
    fn builders_can_reenter_before_the_outer_message_commits() {
        // Given
        let log = MessageFixture::new(3);
        let fixture = log.ui();
        let ui = fixture.borrow();
        // When
        ui.message_log()
            .add(fixture.option_views(), |message| {
                log.add(b"inner-\xff");
                message.bytes(b"outer");
            });
        // Then
        assert_eq!(log.newest_first(), vec![owned(b"outer", 1), owned(b"inner-\xff", 0)]);
    }

    #[test]
    fn messages_are_stored_oldest_first_and_read_back_newest_first() {
        let log = MessageFixture::new(1000);

        log.add(b"first");
        log.add(b"second");
        log.add(b"third");

        assert_eq!(log.stored(), vec![owned(b"first", 0), owned(b"second", 1), owned(b"third", 2)],);
        assert_eq!(log.newest_first(), vec![owned(b"third", 2), owned(b"second", 1), owned(b"first", 0)],);
    }

    /// The number is the running counter, not a position, so it keeps growing while
    /// the limit keeps the log short.
    #[test]
    fn the_limit_keeps_the_newest_messages_and_their_own_numbers() {
        let log = MessageFixture::new(3);

        for text in [b"a", b"b", b"c", b"d", b"e"] {
            log.add(text);
        }

        assert_eq!(log.stored(), vec![owned(b"c", 2), owned(b"d", 3), owned(b"e", 4)],);
    }

    /// A limit of zero covers nothing, so it drops the message that was just added
    /// as well. The comparison is `msg_num + limit >= message_next` against a
    /// counter that has already been advanced past the new message, so this is the
    /// fixed C tmux behaviour rather than a rounding choice made here.
    #[test]
    fn a_zero_limit_keeps_nothing_including_the_new_message() {
        let log = MessageFixture::new(0);

        log.add(b"dropped");

        assert!(
            log.stored()
                .is_empty(),
            "a zero limit kept a message"
        );
    }

    #[test]
    fn a_limit_of_one_keeps_only_the_newest_message() {
        let log = MessageFixture::new(1);

        log.add(b"older");
        log.add(b"newest");

        assert_eq!(log.stored(), vec![owned(b"newest", 1)]);
    }

    /// Given retained binary messages, when the limit shrinks on the next add, then trimming
    /// preserves the new message's serial and C-string byte boundary.
    #[test]
    fn shrinking_retains_the_new_binary_message_and_serial() {
        // Given
        let log = MessageFixture::new(3);
        count_from(&log, 9);
        log.add(b"old-\xff");
        log.add(b"old-\xfe");
        log.set_limit(1);
        // When
        log.add(b"new-\x80\0ignored");
        // Then
        assert_eq!(log.stored(), vec![owned(b"new-\x80", 11)]);
    }

    /// The limit is read on every add, so lowering it takes effect at the next
    /// message rather than at the next server start.
    #[test]
    fn a_changed_limit_applies_to_the_next_message() {
        let log = MessageFixture::new(3);
        log.add(b"a");
        log.add(b"b");
        log.add(b"c");
        assert_eq!(
            log.stored()
                .len(),
            3
        );

        log.set_limit(1);
        log.add(b"d");

        assert_eq!(log.stored(), vec![owned(b"d", 3)]);
    }

    /// Across the `u_int` wrap the comparison wraps with it, which briefly empties
    /// the log even though the limit has not changed. This is odd but it is what
    /// the fixed C tmux does, and `message_number` is user visible, so it is pinned
    /// here rather than quietly corrected.
    #[test]
    fn the_limit_comparison_wraps_with_the_counter() {
        let log = MessageFixture::new(3);
        count_from(&log, u32::MAX - 1);

        // (MAX - 1) + 3 wraps to 1, which is not >= MAX, so the new message goes.
        log.add(b"before wrap");
        assert!(
            log.stored()
                .is_empty(),
            "the wrapped comparison kept a message it drops in C",
        );

        // Now the counter itself wraps to 0 and the sum lands ahead of it again.
        log.add(b"at wrap");
        assert_eq!(log.stored(), vec![owned(b"at wrap", u32::MAX)]);

        log.add(b"after wrap");
        assert_eq!(log.stored(), vec![owned(b"at wrap", u32::MAX), owned(b"after wrap", 0)],);
    }

    /// The message is an arbitrary byte string: it reached the log through `%s`,
    /// which never required UTF-8.
    #[test]
    fn a_message_keeps_its_raw_bytes() {
        let log = MessageFixture::new(1000);

        log.add(b"broken \xff\xfe utf-8");

        assert_eq!(log.stored(), vec![owned(b"broken \xff\xfe utf-8", 0)]);
    }

    /// `xvasprintf` produced a C string, so a message ends at its first NUL
    /// rather than carrying bytes no reader could reach.
    #[test]
    fn a_message_ends_at_its_first_nul() {
        let log = MessageFixture::new(1000);

        log.add(b"visible\0hidden");

        assert_eq!(log.stored(), vec![owned(b"visible", 0)]);
    }

    /// `show-messages` prints the timestamp, so each message has to carry the time
    /// it was recorded rather than a zeroed field.
    #[test]
    fn a_message_records_when_it_arrived() {
        use soma_mux::session;
        let log = MessageFixture::new(1000);
        let before = session::session::SessionTime::now();

        log.add(b"timed");

        let message_log = log
            .ui()
            .borrow()
            .message_log();
        let recorded = message_log.newest_first()[0].time;
        assert!(
            recorded.as_second() >= before.as_second(),
            "message time {} predates the call at {}",
            recorded.as_second(),
            before.as_second(),
        );
    }
}
