use std::str;

use bstr::BString;
use soma_text::c_string::c_string_bytes;

/// Expansion scope corresponding to tmux's `enum monitor_type`.
/// A subscription selects one session, an explicit pane/window ID, or every target in its session.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct MonitorTargetKind(u32);

impl MonitorTargetKind {
    /// Expands once in the monitor's session context, as C `MONITOR_SESSION`.
    pub const MONITOR_SESSION: Self = Self(0);
    /// Expands for the specified pane ID, as C `MONITOR_PANE`.
    pub const MONITOR_PANE: Self = Self(1);
    /// Expands separately for every pane in the session, as C `MONITOR_ALL_PANES`.
    pub const MONITOR_ALL_PANES: Self = Self(2);
    /// Expands for the specified window ID, as C `MONITOR_WINDOW`.
    pub const MONITOR_WINDOW: Self = Self(3);
    /// Expands for every linked window in the session, as C `MONITOR_ALL_WINDOWS`.
    pub const MONITOR_ALL_WINDOWS: Self = Self(4);
}

/// Owned subscription input or single-item scan snapshot, without observation history.
/// `monitor_parse()` preserves raw name/format bytes; `id` is -1 for session and all-target scopes.
#[derive(Clone)]
pub struct MonitorSubscription {
    /// Raw subscription name used for replacement, removal and report identification.
    pub name: BString,
    /// Raw format bytes evaluated when checking this subscription for changes.
    pub format: BString,
    /// Selects which session, pane or window contexts are evaluated.
    pub r#type: MonitorTargetKind,
    /// Public pane/window ID, or -1 when the selected scope needs no explicit ID.
    pub id: i32,
}

bitflags::bitflags! {
    /// Whether to report the first observation and suppress false format values.
    #[derive(Clone, Copy, Debug)]
    pub struct MonitorNotifyFlags: u8 {
        /// C `MONITOR_NOTIFY_INITIAL`: reports the first value even without a previous observation.
        const INITIAL = 0x1;
        /// C `MONITOR_NOTIFY_TRUE`: suppresses reports whose current value is false under format truth rules.
        const TRUE_ONLY = 0x2;
    }
}

/// Port of `monitor_parse()`: parses `name:target:format`, preserving bytes after the second colon up to NUL.
/// Missing separators or invalid targets yield `None`; names and formats need not be UTF-8.
pub fn monitor_parse(value: &[u8]) -> Option<MonitorSubscription> {
    let value = c_string_bytes(value);
    let mut parts = value.splitn(3, |byte| *byte == b':');
    let name = parts.next()?;
    let target = parts.next()?;
    let format = parts.next()?;
    let (r#type, id) = match target {
        b"" => (MonitorTargetKind::MONITOR_SESSION, -1),
        b"%*" => (MonitorTargetKind::MONITOR_ALL_PANES, -1),
        b"@*" => (MonitorTargetKind::MONITOR_ALL_WINDOWS, -1),
        _ if target.first() == Some(&b'%') => {
            (MonitorTargetKind::MONITOR_PANE, monitor_target_id(target, b'%')?)
        }
        _ if target.first() == Some(&b'@') => {
            (MonitorTargetKind::MONITOR_WINDOW, monitor_target_id(target, b'@')?)
        }
        _ => return None,
    };
    Some(MonitorSubscription {
        name: c_string_bytes(name).into(),
        r#type,
        id,
        format: c_string_bytes(format).into(),
    })
}

/// Parses the numeric prefix accepted by `monitor_parse()`'s `%d` target scans.
/// Allows leading ASCII whitespace/sign and trailing bytes; absent, overflowing or negative IDs yield `None`.
fn monitor_target_id(value: &[u8], prefix: u8) -> Option<i32> {
    let mut digits = value.strip_prefix(&[prefix])?;
    while digits
        .first()
        .is_some_and(u8::is_ascii_whitespace)
    {
        digits = &digits[1..];
    }
    let negative = match digits.first() {
        Some(b'+') => {
            digits = &digits[1..];
            false
        }
        Some(b'-') => {
            digits = &digits[1..];
            true
        }
        _ => false,
    };
    let length = digits
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    if length == 0 {
        return None;
    }
    let number = str::from_utf8(&digits[..length])
        .ok()?
        .parse::<i32>()
        .ok()?;
    let number = if negative { -number } else { number };
    (number >= 0).then_some(number)
}

#[cfg(test)]
mod tests {
    use super::{MonitorTargetKind, monitor_parse};

    mod target_spelling {
        use super::{MonitorTargetKind, monitor_parse};

        /// Given target IDs with C numeric prefixes, when parsed, then kind and trailing format bytes stay exact.
        #[test]
        fn numeric_target_prefixes_and_invalid_targets_keep_their_contract() {
            for (input, kind, id) in [
                (b"event:%+12tail:raw-\xff:next".as_slice(), MonitorTargetKind::MONITOR_PANE, 12),
                (b"event:@ 7tail:raw-\xff:next", MonitorTargetKind::MONITOR_WINDOW, 7),
            ] {
                let parsed = monitor_parse(input).unwrap();
                assert!(parsed.r#type == kind);
                assert_eq!(parsed.id, id);
                assert_eq!(parsed.format, b"raw-\xff:next");
            }
            for input in [b"event:%-1:x".as_slice(), b"event:%:x"] {
                assert!(monitor_parse(input).is_none());
            }
            let parsed = monitor_parse(b"event:@*:x\0ignored:tail").unwrap();
            assert!(parsed.r#type == MonitorTargetKind::MONITOR_ALL_WINDOWS);
            assert_eq!(parsed.format, b"x");
        }
    }

    #[test]
    fn subscription_parser_keeps_target_and_format_bytes() {
        for (value, r#type, id, format) in [
            (
                b"session::#{session_name}".as_slice(),
                MonitorTargetKind::MONITOR_SESSION,
                -1,
                b"#{session_name}".as_slice(),
            ),
            (b"pane:%12:#{pane_id}:tail", MonitorTargetKind::MONITOR_PANE, 12, b"#{pane_id}:tail"),
            (b"panes:%*:x", MonitorTargetKind::MONITOR_ALL_PANES, -1, b"x"),
            (b"window:@7:y", MonitorTargetKind::MONITOR_WINDOW, 7, b"y"),
            (b"windows:@*:z", MonitorTargetKind::MONITOR_ALL_WINDOWS, -1, b"z"),
        ] {
            let parsed = monitor_parse(value).expect("valid subscription");
            assert_eq!(
                parsed.name,
                &value[..value
                    .iter()
                    .position(|byte| *byte == b':')
                    .unwrap()]
            );
            assert!(parsed.r#type == r#type);
            assert_eq!(parsed.id, id);
            assert_eq!(parsed.format, format);
        }
        for invalid in [b"missing".as_slice(), b"name:bad:value", b"name:%-1:value"] {
            assert!(monitor_parse(invalid).is_none());
        }
    }
}
