use crate::command::target::{FindFlags, TargetKind};
use crate::platform::bytes::c_string_bytes;

/// Attachment options shared by attach-session and new-session's existing-session branch.
#[derive(Clone, Copy, Default)]
pub(crate) struct AttachRequest<'a> {
    pub target: Option<&'a [u8]>,
    pub detach_others: bool,
    pub kill_others: bool,
    pub read_only: bool,
    pub cwd: Option<&'a [u8]>,
    pub keep_environment: bool,
    pub flags: Option<&'a [u8]>,
}

impl AttachRequest<'_> {
    /// Chooses pane lookup for a separator before NUL; a bare name prefers an unattached session.
    pub(super) fn target_kind(&self) -> (TargetKind, FindFlags) {
        if self
            .target
            .is_some_and(|target| {
                c_string_bytes(target)
                    .iter()
                    .any(|byte| matches!(byte, b':' | b'.'))
            })
        {
            (TargetKind::Pane, FindFlags::empty())
        } else {
            (TargetKind::Session, FindFlags::PREFER_UNATTACHED)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Given raw targets, when selecting their kind, then only a separator before NUL selects a pane.
    #[test]
    fn target_kind_follows_the_separator_rule() {
        // Given
        let cases: [(Option<&[u8]>, TargetKind, FindFlags); 9] = [
            (Some(b"s:1"), TargetKind::Pane, FindFlags::empty()),
            (Some(b"s.1"), TargetKind::Pane, FindFlags::empty()),
            (Some(b":"), TargetKind::Pane, FindFlags::empty()),
            (Some(b"s"), TargetKind::Session, FindFlags::PREFER_UNATTACHED),
            (None, TargetKind::Session, FindFlags::PREFER_UNATTACHED),
            (Some(b""), TargetKind::Session, FindFlags::PREFER_UNATTACHED),
            (Some(b"s\0:1"), TargetKind::Session, FindFlags::PREFER_UNATTACHED),
            (Some(b"\xff:1"), TargetKind::Pane, FindFlags::empty()),
            (Some(b"\xff"), TargetKind::Session, FindFlags::PREFER_UNATTACHED),
        ];
        for (target, kind, flags) in cases {
            let request = AttachRequest {
                target,
                ..Default::default()
            };
            // When / Then
            assert_eq!(request.target_kind(), (kind, flags), "target {target:?}");
        }
    }
}
