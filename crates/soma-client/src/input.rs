//! The input side of a server-side client: key tables, paste detection, click/repeat/pan
//! state and pending input requests. Dispatch and clock sampling stay with the aggregate.

use std::collections::VecDeque;

use jiff::{SignedDuration, Timestamp};
use soma_config::key_bindings::key_table_ref::KeyTableRef;
use soma_emulator::input::parser::input_request::InputRequestId;
use soma_kernel::client_flags::ClientFlags;
use soma_kernel::geometry::Point;
use soma_kernel::key::key::{Key, MouseLocation};
use soma_kernel::model_key::WindowKey;
use soma_kernel::mouse::MouseEvent;
use soma_kernel::pane_id::PaneId;
use soma_platform::log::log_bytes::LogBytes;
use soma_runtime::deadlines::DeadlineDispatchOrder;

use crate::client_keys::ClientKeys;

const PASTE_TIME_LIMIT_SECONDS: i64 = 5;

/// Paste timing; the wire-visible client flags remain the single source of paste mode.
#[derive(Default)]
struct ClientPaste {
    /// Start of the current bracket/inferred paste in server-clock seconds; flags decide whether it is active.
    since: i64,
}

impl ClientPaste {
    /// Reports expiry strictly after five server-clock seconds from paste start,
    /// leaving flag clearing to the caller's input path. `now` uses the same server-clock seconds as paste start.
    fn expired(&self, now: i64) -> bool {
        now - self.since > PASTE_TIME_LIMIT_SECONDS
    }

    /// Port of `server_client_is_bracket_paste()`: delimiters toggle the wire
    /// flag and record start time but return false themselves. Only intervening
    /// content returns true; terminal forwarding handles the delimiter bytes. `now` is server-clock seconds.
    fn is_bracket_paste(&mut self, now: i64, flags: &mut ClientFlags, key: Key, name: &[u8]) -> bool {
        if key.base() == Key::PASTE_START {
            flags.insert(ClientFlags::BRACKET_PASTING);
            self.since = now;
            soma_platform::log_debug!("{}: bracket paste on", LogBytes::new(name));
            return false;
        }
        if key.base() == Key::PASTE_END {
            flags.remove(ClientFlags::BRACKET_PASTING);
            soma_platform::log_debug!("{}: bracket paste off", LogBytes::new(name));
            return false;
        }
        flags.intersects(ClientFlags::BRACKET_PASTING)
    }

    /// Port of `server_client_is_assume_paste()`: infers paste from nonnegative
    /// subsecond activity gaps strictly below `threshold` milliseconds, only
    /// without bracket-paste support. The first qualifying gap starts timing
    /// but returns false; subsequent gaps return true, and a slower gap clears
    /// ASSUME_PASTING. Explicit bracket paste or threshold zero is a no-op.
    /// The aggregate supplies sampled activity timestamps and `now` in server-clock seconds instead of C globals.
    fn is_assume_paste(
        &mut self,
        now: i64,
        flags: &mut ClientFlags,
        activity: (Timestamp, Timestamp),
        threshold: i64,
        has_bracket_paste: bool,
        name: &[u8],
    ) -> bool {
        if flags.intersects(ClientFlags::BRACKET_PASTING) {
            return false;
        }
        if threshold == 0 {
            return false;
        }
        if has_bracket_paste {
            return false;
        }
        let (current, previous) = activity;
        let elapsed = SignedDuration::from_micros(current.as_microsecond() - previous.as_microsecond());
        if elapsed >= SignedDuration::ZERO
            && elapsed < SignedDuration::from_secs(1)
            && elapsed.as_micros() < i128::from(threshold) * 1_000
        {
            if flags.intersects(ClientFlags::ASSUME_PASTING) {
                return true;
            }
            flags.insert(ClientFlags::ASSUME_PASTING);
            self.since = now;
            soma_platform::log_debug!("{}: assume paste on", LogBytes::new(name));
            return false;
        }
        if flags.intersects(ClientFlags::ASSUME_PASTING) {
            flags.remove(ClientFlags::ASSUME_PASTING);
            soma_platform::log_debug!("{}: assume paste off", LogBytes::new(name));
        }
        false
    }
}

/// Local input history and counted key-table ownership, without dispatch or model lookup.
pub(crate) struct Input {
    activity_time: Timestamp,
    last_activity_time: Timestamp,
    /// Accept-time ordering token, independent of whether the repeat deadline is currently armed.
    repeat_deadline_order: Option<DeadlineDispatchOrder>,
    /// Stable tie-break order for delayed double-click delivery; absent before accept-time setup.
    click_deadline_order: Option<DeadlineDispatchOrder>,
    /// `None` until a click is saved; pane absence separately allows clicks on non-pane regions to match.
    click_location: Option<MouseLocation>,
    click_pane: Option<PaneId>,
    click_button: u32,
    click_event: MouseEvent,
    /// Parser-owned requests awaiting replies from this client's terminal.
    input_requests: VecDeque<InputRequestId>,
    keys: ClientKeys,
    paste: ClientPaste,
    /// Window identity for manual viewport offsets; `None` selects automatic tracking without erasing `pan`.
    pan_window: Option<WindowKey>,
    /// Saved viewport origin in window cells, not pixels or pane-relative coordinates.
    pan: Point,
}

impl Default for Input {
    fn default() -> Self {
        Self {
            activity_time: Timestamp::UNIX_EPOCH,
            last_activity_time: Timestamp::UNIX_EPOCH,
            repeat_deadline_order: None,
            click_deadline_order: None,
            click_location: None,
            click_pane: None,
            click_button: 0,
            click_event: MouseEvent::default(),
            input_requests: VecDeque::new(),
            keys: ClientKeys::default(),
            paste: ClientPaste::default(),
            pan_window: None,
            pan: Point::default(),
        }
    }
}

impl Input {
    /// Builds empty input history; accept-time setup supplies activity, deadline orders and the initial key table.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Last wall-clock activity sample, the Unix epoch until accept-time initialization.
    pub(crate) fn activity_time(&self) -> Timestamp {
        self.activity_time
    }

    /// Activity sample saved just before the most recent key, used to infer paste; initially the Unix epoch.
    pub(crate) fn last_activity_time(&self) -> Timestamp {
        self.last_activity_time
    }

    /// Updates activity without shifting key history, as required for initial setup and client wakeup.
    pub(crate) fn touch_activity(&mut self, time: Timestamp) {
        self.activity_time = time;
    }

    /// Records the preceding key timestamp before committing this input's activity.
    pub(crate) fn record_key_activity(&mut self, time: Timestamp) {
        self.last_activity_time = self.activity_time;
        self.activity_time = time;
    }

    /// Retains a separate owner for use across callbacks.
    pub(crate) fn key_table_ref(&self) -> Option<KeyTableRef> {
        self.keys
            .table_ref()
            .map(KeyTableRef::retain)
    }

    /// Borrows the selected table for a non-reentrant projection.
    pub(crate) fn key_table(&self) -> Option<&KeyTableRef> {
        self.keys
            .table_ref()
    }

    /// Replaces the client's counted key-table reference.
    pub(crate) fn set_key_table(&mut self, key_table: KeyTableRef) -> Option<KeyTableRef> {
        self.keys
            .set_table(key_table)
    }

    /// Releases the client's counted key-table reference at client teardown.
    pub(crate) fn clear_key_table(&mut self) -> Option<KeyTableRef> {
        self.keys
            .clear_table()
    }

    /// Port of `server_client_key_table_activity_diff()`: elapsed milliseconds from table activation to activity.
    /// Negative deltas floor then wrap into the unsigned timeout value, preserving C's comparison semantics.
    ///
    /// # Panics
    /// Panics if no active key-table reference is installed.
    pub(crate) fn key_table_activity_diff(&self) -> u64 {
        self.keys
            .activity_diff(self.activity_time)
    }

    /// Last dispatched binding key for repeat matching; a fresh client has C's zero key, not `Key::NONE`.
    pub(crate) fn last_key(&self) -> Key {
        self.keys
            .last_key()
    }

    /// Saves the binding dispatched by the key path without changing table ownership or repeat deadlines.
    pub(crate) fn record_key_binding(&mut self, key: Key) {
        self.keys
            .record_binding(key);
    }

    /// Port of `server_client_is_bracket_paste()` through local paste state; `now` is server-clock seconds.
    /// Delimiters toggle the supplied flags but return false; only intervening contents count as paste.
    pub(crate) fn is_bracket_paste(&mut self, now: i64, flags: &mut ClientFlags, key: Key, name: &[u8]) -> bool {
        self.paste
            .is_bracket_paste(now, flags, key, name)
    }

    /// Port of `server_client_is_assume_paste()` through local activity history after `record_key_activity`.
    /// `threshold` is milliseconds (zero disables inference); `now` is server-clock seconds. The first fast gap
    /// starts timing but returns false. Terminal bracket-paste support or active bracket paste bypasses inference.
    pub(crate) fn is_assume_paste(
        &mut self,
        now: i64,
        flags: &mut ClientFlags,
        threshold: i64,
        has_bracket_paste: bool,
        name: &[u8],
    ) -> bool {
        self.paste
            .is_assume_paste(
                now,
                flags,
                (self.activity_time, self.last_activity_time()),
                threshold,
                has_bracket_paste,
                name,
            )
    }

    /// Whether paste age strictly exceeds five server-clock seconds; callers check active flags and clear them.
    pub(crate) fn paste_expired(&self, now: i64) -> bool {
        self.paste
            .expired(now)
    }

    /// Saved mouse report for deferred double-click synthesis; the default report applies before the first click.
    pub(crate) fn click_event(&self) -> MouseEvent {
        self.click_event
    }

    /// Clicks continue only on the same button, region and pane.
    pub(crate) fn click_matches(&self, button: u32, location: MouseLocation, pane: Option<PaneId>) -> bool {
        self.click_button == button && self.click_location == Some(location) && self.click_pane == pane
    }

    /// Saves the mouse report, region, pane and button for click-sequence
    /// matching and later synthetic double-click delivery. Returns the existing
    /// deadline-order token; the caller separately arms the click deadline.
    pub(crate) fn record_click(
        &mut self,
        event: MouseEvent,
        location: MouseLocation,
        pane: Option<PaneId>,
    ) -> Option<DeadlineDispatchOrder> {
        self.click_event = event;
        self.click_button = event.button;
        self.click_location = Some(location);
        self.click_pane = pane;
        self.click_deadline_order()
    }

    /// Repeat deadline's stable tie-break token, absent before setup; not a duration or an armed-state query.
    pub(crate) fn repeat_deadline_order(&self) -> Option<DeadlineDispatchOrder> {
        self.repeat_deadline_order
    }

    /// Assigns accept-time repeat ordering without arming or resetting the repeat deadline.
    pub(crate) fn set_repeat_deadline_order(&mut self, order: DeadlineDispatchOrder) {
        self.repeat_deadline_order = Some(order);
    }

    /// Click deadline's stable tie-break token, absent before setup; repeated clicks reuse it when arming deadlines.
    pub(crate) fn click_deadline_order(&self) -> Option<DeadlineDispatchOrder> {
        self.click_deadline_order
    }

    /// Assigns accept-time click ordering without scheduling synthetic double-click delivery.
    pub(crate) fn set_click_deadline_order(&mut self, order: DeadlineDispatchOrder) {
        self.click_deadline_order = Some(order);
    }

    /// Returns the stored pan-window key without checking whether it still resolves.
    pub(crate) fn pan_window_key(&self) -> Option<WindowKey> {
        self.pan_window
    }

    /// Selects the manual-pan window; `None` restores automatic tracking while keeping the saved offsets.
    pub(crate) fn set_pan_window_key(&mut self, window: Option<WindowKey>) {
        self.pan_window = window;
    }

    /// Saved viewport origin in window cells; relevant only when a pan-window identity is selected.
    pub(crate) fn pan(&self) -> Point {
        self.pan
    }

    /// Stores caller-clamped window-cell offsets without changing the selected window or issuing redraw.
    pub(crate) fn set_pan(&mut self, pan: Point) {
        self.pan = pan;
    }

    /// Borrows queued parser-owned terminal reply request IDs in FIFO order without extending their lifetimes.
    pub(crate) fn input_requests(&self) -> &VecDeque<InputRequestId> {
        &self.input_requests
    }

    /// Lends the reply FIFO for admission/completion/cancellation; request ownership remains with the input parser.
    pub(crate) fn input_requests_mut(&mut self) -> &mut VecDeque<InputRequestId> {
        &mut self.input_requests
    }
}

#[cfg(test)]
mod tests {
    mod client_paste {
        use super::super::{ClientFlags, ClientPaste, Key, Timestamp};
        use crate::client::Client;
        use crate::test_fixtures::ClientFixture;

        mod assume_interval {
            use super::*;

            /// Given successive input samples, when paste is inferred, then only subsecond deltas below the limit count.
            #[test]
            fn threshold_crosses_seconds_but_rejects_clock_reversal() {
                // Given
                let previous = Timestamp::new(123, 999_000_000).unwrap();
                let cases = [
                    (124, 0, true),
                    (124, 999, true),
                    (124, 1_000, false),
                    (123, 998_999, false),
                    (125, 0, false),
                ];
                for (seconds, microseconds, expected) in cases {
                    let mut paste = ClientPaste::default();
                    let mut flags = ClientFlags::ASSUME_PASTING;
                    // When
                    let inferred = paste.is_assume_paste(
                        123,
                        &mut flags,
                        (Timestamp::new(seconds, microseconds * 1_000).unwrap(), previous),
                        2,
                        false,
                        b"interval",
                    );
                    // Then
                    assert_eq!(inferred, expected, "{seconds}.{microseconds:06}");
                    assert_eq!(flags.contains(ClientFlags::ASSUME_PASTING), expected);
                }
            }
        }

        mod bracket {
            use super::*;

            /// Given a client, when bracket delimiters surround input, then only the contents count as paste.
            #[test]
            fn delimiters_toggle_paste_without_becoming_contents() {
                // Given
                let fixture = ClientFixture::new();
                let mut client = Client::empty();
                // When / Then
                assert!(
                    !client.is_bracket_paste(fixture.borrow(), Key::PASTE_START),
                    "start delimiter counted as contents"
                );
                assert!(
                    client.is_bracket_paste(fixture.borrow(), Key::from_char('x')),
                    "bracket contents not recognized"
                );
                assert!(
                    !client.is_bracket_paste(fixture.borrow(), Key::PASTE_END),
                    "end delimiter counted as contents"
                );
                assert!(
                    !client
                        .flags()
                        .contains(ClientFlags::BRACKET_PASTING),
                    "end did not clear paste flag"
                );
                assert!(
                    !client.is_bracket_paste(fixture.borrow(), Key::from_char('x')),
                    "paste remained active after end"
                );
            }
        }
    }

    use jiff::Timestamp;
    use soma_kernel::client_flags::ClientFlags;
    use soma_kernel::geometry::Point;
    use soma_kernel::key::key::{Key, MouseLocation};
    use soma_kernel::model_key::WindowKey;
    use soma_kernel::mouse::MouseEvent;
    use soma_runtime::deadlines::DeadlineDispatchOrder;

    use super::Input;

    #[test]
    fn new_matches_empty_input_defaults() {
        let mut input = Input::new();
        assert_eq!(input.activity_time(), Timestamp::UNIX_EPOCH);
        assert_eq!(input.last_activity_time(), Timestamp::UNIX_EPOCH);
        assert_eq!(input.repeat_deadline_order(), None);
        assert_eq!(input.click_deadline_order(), None);
        assert_eq!(input.click_location, None);
        assert_eq!(input.click_pane, None);
        assert_eq!(input.click_button, 0);
        assert_eq!(
            input
                .click_event()
                .button,
            0
        );
        assert!(
            input
                .key_table_ref()
                .is_none()
        );
        assert_eq!(input.last_key(), Key::default());
        assert!(
            input
                .input_requests()
                .is_empty()
        );
        assert!(
            input
                .input_requests_mut()
                .pop_front()
                .is_none()
        );
        assert_eq!(input.pan_window_key(), None);
        assert_eq!(input.pan(), Point::default());
        assert!(!input.paste_expired(5));
        assert!(input.paste_expired(6));
    }

    #[test]
    fn activity_binding_deadlines_and_pan_round_trip() {
        let mut input = Input::new();
        let previous = Timestamp::new(123, 999_000_000).unwrap();
        let current = Timestamp::new(124, 0).unwrap();
        input.touch_activity(previous);
        assert_eq!(input.last_activity_time(), Timestamp::UNIX_EPOCH);
        input.record_key_activity(current);
        assert_eq!(input.last_activity_time(), previous);
        assert_eq!(input.activity_time(), current);
        input.record_key_binding(Key::from_char('r'));
        assert_eq!(input.last_key(), Key::from_char('r'));
        assert!(
            input
                .clear_key_table()
                .is_none()
        );
        assert_eq!(input.last_key(), Key::from_char('r'));
        let repeat = DeadlineDispatchOrder::new(1).unwrap();
        let click = DeadlineDispatchOrder::new(2).unwrap();
        input.set_repeat_deadline_order(repeat);
        input.set_click_deadline_order(click);
        assert_eq!(input.repeat_deadline_order(), Some(repeat));
        assert_eq!(input.click_deadline_order(), Some(click));
        input.set_pan(Point {
            x: 3,
            y: 4,
        });
        assert_eq!(
            input.pan(),
            Point {
                x: 3,
                y: 4
            }
        );
        use soma_slots::slot_map::SlotMap;
        let mut windows = SlotMap::<WindowKey, ()>::new();
        let window = windows.insert(());
        input.set_pan_window_key(Some(window));
        assert_eq!(input.pan_window_key(), Some(window));
        input.set_pan_window_key(None);
        assert_eq!(input.pan_window_key(), None);
    }

    #[test]
    fn clicks_match_only_the_recorded_button_region_and_pane() {
        use soma_kernel::pane_id;
        let mut input = Input::new();
        let order = DeadlineDispatchOrder::new(2).unwrap();
        input.set_click_deadline_order(order);
        let mouse = MouseEvent {
            button: 1,
            x: 3,
            y: 4,
            ..MouseEvent::default()
        };
        let pane = Some(pane_id::PaneId::new(7));
        assert!(!input.click_matches(1, MouseLocation::Pane, pane));
        assert_eq!(input.record_click(mouse, MouseLocation::Pane, pane), Some(order));
        assert!(input.click_matches(1, MouseLocation::Pane, pane));
        assert!(!input.click_matches(2, MouseLocation::Pane, pane));
        assert!(!input.click_matches(1, MouseLocation::Status, pane));
        assert!(!input.click_matches(1, MouseLocation::Pane, None));
        assert_eq!(
            input
                .click_event()
                .x,
            3
        );
        assert_eq!(
            input
                .click_event()
                .y,
            4
        );
        input.record_click(mouse, MouseLocation::Pane, None);
        assert!(input.click_matches(1, MouseLocation::Pane, None));
    }

    #[test]
    fn assume_paste_uses_explicit_time_and_strict_activity_boundaries() {
        let mut input = Input::new();
        let mut flags = ClientFlags::empty();
        input.touch_activity(Timestamp::new(123, 999_000_000).unwrap());
        input.record_key_activity(Timestamp::new(124, 0).unwrap());
        assert!(!input.is_assume_paste(50, &mut flags, 2, false, b"input"));
        assert!(flags.contains(ClientFlags::ASSUME_PASTING));
        assert!(!input.paste_expired(55));
        assert!(input.paste_expired(56));
        input.record_key_activity(Timestamp::new(124, 1_999_000).unwrap());
        assert!(input.is_assume_paste(80, &mut flags, 2, false, b"input"));
        assert!(input.paste_expired(56), "continuing paste replaced its start time");
        input.record_key_activity(Timestamp::new(124, 3_999_000).unwrap());
        assert!(!input.is_assume_paste(80, &mut flags, 2, false, b"input"));
        assert!(!flags.contains(ClientFlags::ASSUME_PASTING));
        input.record_key_activity(Timestamp::new(124, 3_998_000).unwrap());
        assert!(!input.is_assume_paste(80, &mut flags, 2, false, b"input"));
        assert!(!flags.contains(ClientFlags::ASSUME_PASTING));
    }

    #[test]
    fn bracket_delimiters_and_assume_bypasses_preserve_root_flags() {
        let mut input = Input::new();
        let mut flags = ClientFlags::ASSUME_PASTING;
        assert!(!input.is_bracket_paste(100, &mut flags, Key::PASTE_START, b"input"));
        assert!(input.is_bracket_paste(101, &mut flags, Key::from_char('x'), b"input"));
        assert!(!input.is_assume_paste(101, &mut flags, 2, false, b"input"));
        assert!(!input.is_bracket_paste(101, &mut flags, Key::PASTE_END, b"input"));
        assert!(!input.is_assume_paste(101, &mut flags, 0, false, b"input"));
        assert!(!input.is_assume_paste(101, &mut flags, 2, true, b"input"));
        assert_eq!(flags, ClientFlags::ASSUME_PASTING);
        assert!(!input.paste_expired(105));
        assert!(input.paste_expired(106));
    }
}
